use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui::{
    App, ClipboardItem, Context, CursorStyle, FocusHandle, KeyDownEvent, Menu, MenuItem,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PathPromptOptions, Pixels, Point,
    Render, RenderImage, ScrollWheelEvent, SystemMenuType, Window, actions, div, img, prelude::*,
    px, rgb, rgba,
};
use pdfium_render::prelude::Pdfium;

use crate::commands::{self, CommandId, CommandSpec};
use crate::config::{self, AppConfig, DarkPalette};
use crate::history::{self, DocumentHistory, RecentDoc};
use crate::layout::{DocumentLayout, PageSlot, fit_width_zoom};
use crate::pdf::{self, PageCache, PageCacheKey, PdfDoc, TocEntry};
use crate::text::{PageText, TextPos, TextSelection};

actions!(
    newpdf,
    [
        MenuOpenFile,
        MenuRecentDocuments,
        MenuPreviousDocument,
        MenuPrint,
        MenuCopy,
        MenuFitToWidth,
        MenuZoomIn,
        MenuZoomOut,
        MenuResetZoom,
        MenuToggleDarkMode,
        MenuTableOfContents,
        MenuCommandPalette,
        MenuShortcuts,
        MenuEditConfig,
        MenuReloadConfig,
        MenuHide,
        MenuHideOthers,
        MenuShowAll,
        MenuMinimize,
        MenuCloseWindow,
        MenuQuit,
    ]
);

const MIN_ZOOM: f32 = 0.25;
const MAX_ZOOM: f32 = 8.0;
const VIEWPORT_PADDING: f32 = 24.0;
const OVERSCAN_PX: f32 = 220.0;
const LINE_SCROLL_PX: f32 = 36.0;
const MAX_PICKER_ROWS: usize = 9;
const MAX_PALETTE_ROWS: usize = 10;
const MAX_TOC_ROWS: usize = 14;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ActiveOverlay {
    None,
    RecentPicker,
    CommandPalette,
    KeybindingsHelp,
    TableOfContents,
}

/// Initial launch state for the PDF viewer window.
pub struct ViewerLaunch {
    pub pdfium: &'static Pdfium,
    pub doc: Option<PdfDoc<'static>>,
    pub doc_path: Option<PathBuf>,
    pub file_name: Option<String>,
    pub config: AppConfig,
    pub config_path: PathBuf,
    pub history: DocumentHistory,
    pub history_path: PathBuf,
    pub initial_notice: Option<String>,
}

/// Main Sioyek-style PDF viewer view.
pub struct PdfViewer {
    pdfium: &'static Pdfium,
    doc: Option<PdfDoc<'static>>,
    doc_path: Option<PathBuf>,
    cache: PageCache,
    config: AppConfig,
    config_path: PathBuf,
    history: DocumentHistory,
    history_path: PathBuf,
    zoom: f32,
    scroll_x: f32,
    scroll_y: f32,
    dark_mode: bool,
    focus_handle: FocusHandle,
    file_name: Option<String>,
    status_notice: Option<String>,
    last_viewport_w: f32,
    last_viewport_h: f32,
    overlay: ActiveOverlay,
    recent_query: String,
    recent_selected: usize,
    command_query: String,
    command_selected: usize,
    toc_query: String,
    toc_selected: usize,
    text_cache: HashMap<usize, PageText>,
    selection: Option<TextSelection>,
    is_selecting: bool,
    selection_dragged: bool,
    drag_origin: Option<Point<Pixels>>,
}

impl Drop for PdfViewer {
    fn drop(&mut self) {
        self.save_current_position();
    }
}

impl PdfViewer {
    /// Creates the viewer, restores any saved position, and claims keyboard focus.
    pub fn new(launch: ViewerLaunch, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus_handle = cx.focus_handle();
        focus_handle.focus(window);

        cx.on_app_quit(|viewer, _cx| {
            viewer.save_current_position();
            async {}
        })
        .detach();

        let canonical_doc_path = launch
            .doc_path
            .as_deref()
            .map(history::canonicalize_or_keep);

        let restored = canonical_doc_path
            .as_deref()
            .and_then(|p| launch.history.get(p))
            .cloned();

        let zoom = restored
            .as_ref()
            .map(|r| r.zoom.clamp(MIN_ZOOM, MAX_ZOOM))
            .unwrap_or(launch.config.default_zoom);
        let scroll_x = restored.as_ref().map(|r| r.scroll_x).unwrap_or(0.0);
        let scroll_y = restored.as_ref().map(|r| r.scroll_y).unwrap_or(0.0);

        let dark_mode = launch.config.dark_mode;
        let cache = PageCache::new(launch.config.cache_pages);
        let last_viewport_w = launch.config.window_width;
        let last_viewport_h = launch.config.window_height.max(100.0);

        let mut viewer = Self {
            pdfium: launch.pdfium,
            doc: launch.doc,
            doc_path: canonical_doc_path,
            cache,
            config: launch.config,
            config_path: launch.config_path,
            history: launch.history,
            history_path: launch.history_path,
            zoom,
            scroll_x,
            scroll_y,
            dark_mode,
            focus_handle,
            file_name: launch.file_name,
            status_notice: launch.initial_notice,
            last_viewport_w,
            last_viewport_h,
            overlay: ActiveOverlay::None,
            recent_query: String::new(),
            recent_selected: 0,
            command_query: String::new(),
            command_selected: 0,
            toc_query: String::new(),
            toc_selected: 0,
            text_cache: HashMap::new(),
            selection: None,
            is_selecting: false,
            selection_dragged: false,
            drag_origin: None,
        };
        viewer.clamp_scroll();
        viewer.save_current_position();
        viewer
    }

    fn current_layout(&self) -> Option<DocumentLayout> {
        let doc = self.doc.as_ref()?;
        Some(DocumentLayout::new(
            doc.pages(),
            self.zoom,
            self.config.page_gap_px,
            VIEWPORT_PADDING,
        ))
    }

    fn scroll_bounds(&self, layout: &DocumentLayout) -> (f32, f32) {
        let max_x = (layout.max_page_width + VIEWPORT_PADDING * 2.0 - self.last_viewport_w).max(0.0);
        let max_y = (layout.total_height - self.last_viewport_h).max(0.0);
        (max_x, max_y)
    }

    fn clamp_scroll(&mut self) {
        if let Some(layout) = self.current_layout() {
            let (max_x, max_y) = self.scroll_bounds(&layout);
            self.scroll_x = self.scroll_x.clamp(0.0, max_x);
            self.scroll_y = self.scroll_y.clamp(0.0, max_y);
        } else {
            self.scroll_x = 0.0;
            self.scroll_y = 0.0;
        }
    }

    fn save_current_position(&mut self) {
        let (Some(doc), Some(path), Some(file_name)) =
            (&self.doc, &self.doc_path, &self.file_name)
        else {
            return;
        };

        let layout = DocumentLayout::new(
            doc.pages(),
            self.zoom,
            self.config.page_gap_px,
            VIEWPORT_PADDING,
        );
        let page_index = layout.current_page_at(self.scroll_y, self.last_viewport_h);

        self.history.record(RecentDoc {
            path: path.clone(),
            file_name: file_name.clone(),
            scroll_x: self.scroll_x,
            scroll_y: self.scroll_y,
            zoom: self.zoom,
            page_index,
            page_count: doc.page_count(),
            last_opened_unix: history::now_unix_secs(),
        });
        self.history.persist(&self.history_path);
    }

    fn scroll_by(&mut self, dx: f32, dy: f32) {
        self.scroll_x += dx;
        self.scroll_y += dy;
        self.clamp_scroll();
        self.status_notice = None;
    }

    fn jump_to_page(&mut self, page_index: usize) {
        if let Some(layout) = self.current_layout() {
            let last = layout.slots.len().saturating_sub(1);
            let target = page_index.min(last);
            self.scroll_y = layout.page_scroll_top(target);
            self.clamp_scroll();
            self.status_notice = None;
        }
    }

    fn set_zoom(&mut self, new_zoom: f32) {
        let clamped = new_zoom.clamp(MIN_ZOOM, MAX_ZOOM);
        if (clamped - self.zoom).abs() > f32::EPSILON {
            let ratio = clamped / self.zoom;
            let center_x = self.scroll_x + self.last_viewport_w * 0.5;
            let center_y = self.scroll_y + self.last_viewport_h * 0.5;
            self.zoom = clamped;
            self.scroll_x = center_x * ratio - self.last_viewport_w * 0.5;
            self.scroll_y = center_y * ratio - self.last_viewport_h * 0.5;
            self.clamp_scroll();
            self.status_notice = None;
        }
    }

    fn fit_to_width(&mut self) {
        if let Some(layout) = self.current_layout()
            && let Some(doc) = &self.doc
        {
            let current = layout.current_page_at(self.scroll_y, self.last_viewport_h);
            if let Some(dims) = doc.pages().get(current) {
                let target = fit_width_zoom(self.last_viewport_w, dims.width_pt, VIEWPORT_PADDING);
                self.set_zoom(target);
                self.scroll_x = 0.0;
                self.clamp_scroll();
            }
        }
    }

    fn active_dark_palette(&self) -> Option<DarkPalette> {
        if self.dark_mode {
            Some(self.config.dark_palette())
        } else {
            None
        }
    }

    fn drop_evicted_images(window: &mut Window, images: Vec<Arc<RenderImage>>) {
        for img in images {
            let _ = window.drop_image(img);
        }
    }

    fn get_or_render_page(
        &mut self,
        page_index: usize,
        page_w: f32,
        window: &mut Window,
    ) -> Result<Arc<RenderImage>, String> {
        let doc = self
            .doc
            .as_ref()
            .ok_or_else(|| "No document open".to_owned())?;
        let scale = window.scale_factor().max(1.0);
        let target_width_px = (page_w * scale).round().max(200.0) as u32;
        let dark_palette = self.active_dark_palette();
        let lcd_text = self.config.lcd_text;

        let key = PageCacheKey {
            page_index,
            target_width_px,
            dark_palette,
            lcd_text,
        };

        if let Some(cached) = self.cache.get(key) {
            return Ok(cached);
        }

        match doc.render_page_bgra(page_index, target_width_px, dark_palette, lcd_text) {
            Ok(bitmap) => {
                let image = bitmap.to_render_image();
                if let Some(evicted) = self.cache.insert(key, image.clone()) {
                    let _ = window.drop_image(evicted);
                }
                Ok(image)
            }
            Err(err) => Err(err.to_string()),
        }
    }

    fn open_path(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        self.save_current_position();
        let canonical = history::canonicalize_or_keep(path);

        match PdfDoc::open(self.pdfium, &canonical) {
            Ok(new_doc) => {
                let cleared = self.cache.clear();
                Self::drop_evicted_images(window, cleared);

                let file_name = canonical
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| canonical.display().to_string());
                window.set_window_title(&format!("NewPdf — {file_name}"));

                let saved = self.history.get(&canonical).cloned();
                self.doc = Some(new_doc);
                self.doc_path = Some(canonical);
                self.file_name = Some(file_name);
                self.overlay = ActiveOverlay::None;
                self.recent_query.clear();
                self.command_query.clear();
                self.toc_query.clear();
                self.text_cache.clear();
                self.selection = None;
                self.is_selecting = false;
                self.selection_dragged = false;
                self.drag_origin = None;

                if let Some(prev) = saved {
                    self.zoom = prev.zoom.clamp(MIN_ZOOM, MAX_ZOOM);
                    self.scroll_x = prev.scroll_x;
                    self.scroll_y = prev.scroll_y;
                } else {
                    self.zoom = self.config.default_zoom;
                    self.scroll_x = 0.0;
                    self.scroll_y = 0.0;
                }

                self.clamp_scroll();
                self.save_current_position();
                self.status_notice = None;
                cx.notify();
            }
            Err(err) => {
                self.status_notice = Some(err.to_string());
                cx.notify();
            }
        }
    }

    fn open_file_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Open PDF".into()),
        });

        cx.spawn_in(window, async move |this, cx| {
            let selection = rx.await;
            let _ = this.update_in(cx, |viewer, window, cx| {
                match selection {
                    Ok(Ok(Some(paths))) => {
                        if let Some(path) = paths.into_iter().next() {
                            viewer.open_path(&path, window, cx);
                        }
                    }
                    Ok(Ok(None)) => {}
                    Ok(Err(err)) => {
                        viewer.status_notice = Some(format!("Open dialog error: {err}"));
                    }
                    Err(_) => {
                        viewer.status_notice = Some("Open dialog cancelled".to_owned());
                    }
                }
                viewer.focus_handle.focus(window);
                cx.activate(true);
                cx.notify();
            });
        })
        .detach();
    }

    fn open_recent_picker(&mut self) {
        self.save_current_position();
        self.recent_query.clear();
        let items = self.history.filtered("");
        self.recent_selected = if items.len() > 1
            && self
                .doc_path
                .as_ref()
                .is_some_and(|cur| &items[0].path == cur)
        {
            1
        } else {
            0
        };
        self.overlay = ActiveOverlay::RecentPicker;
        self.status_notice = None;
    }

    fn open_command_palette(&mut self) {
        self.command_query.clear();
        self.command_selected = 0;
        self.overlay = ActiveOverlay::CommandPalette;
        self.status_notice = None;
    }

    fn open_toc(&mut self) {
        let Some(doc) = &self.doc else {
            self.status_notice = Some("No document open".to_owned());
            return;
        };
        self.toc_query.clear();
        let current_page = self
            .current_layout()
            .map(|l| l.current_page_at(self.scroll_y, self.last_viewport_h))
            .unwrap_or(0);

        let mut best_idx = 0;
        for (i, entry) in doc.toc().iter().enumerate() {
            if entry.page_index.is_some_and(|p| p <= current_page) {
                best_idx = i;
            }
        }
        self.toc_selected = best_idx;
        self.overlay = ActiveOverlay::TableOfContents;
        self.status_notice = None;
    }

    fn jump_to_toc_entry(&mut self, entry: &TocEntry) {
        let Some(page_idx) = entry.page_index else {
            self.overlay = ActiveOverlay::None;
            self.status_notice = Some("Heading has no page target".to_owned());
            return;
        };
        if let Some(layout) = self.current_layout() {
            let last = layout.slots.len().saturating_sub(1);
            let target = page_idx.min(last);
            let slot = layout.slots[target];
            let target_y = if let Some(y_pt) = entry.y_offset_pt {
                (slot.top + y_pt * self.zoom - VIEWPORT_PADDING).max(0.0)
            } else {
                layout.page_scroll_top(target)
            };
            self.scroll_y = target_y;
            self.clamp_scroll();
            self.status_notice = None;
        }
        self.overlay = ActiveOverlay::None;
        self.toc_query.clear();
    }

    fn switch_to_previous_doc(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.save_current_position();
        let prev_path = self
            .history
            .previous_existing(self.doc_path.as_deref())
            .map(|entry| entry.path.clone());

        if let Some(path) = prev_path {
            self.open_path(&path, window, cx);
        } else {
            self.status_notice = Some("No previous recent document".to_owned());
            cx.notify();
        }
    }

    fn print_current_doc(&mut self) {
        if let Some(path) = &self.doc_path {
            match crate::print::print_pdf(path) {
                Ok(()) => {
                    self.status_notice = Some("Print dialog opened".to_owned());
                }
                Err(err) => {
                    self.status_notice = Some(format!("Print failed: {err}"));
                }
            }
        } else {
            self.status_notice = Some("No document to print".to_owned());
        }
    }

    fn reload_config(&mut self, window: &mut Window) {
        let (new_config, notice) = config::load_or_create(&self.config_path);
        let render_changed = self.config.dark_palette() != new_config.dark_palette()
            || self.config.lcd_text != new_config.lcd_text;

        if render_changed {
            let cleared = self.cache.clear();
            Self::drop_evicted_images(window, cleared);
        }

        let evicted = self.cache.set_capacity(new_config.cache_pages);
        Self::drop_evicted_images(window, evicted);

        self.config = new_config;
        self.clamp_scroll();
        self.status_notice = Some(notice.unwrap_or_else(|| "Config reloaded".to_owned()));
    }

    fn open_config_in_editor(&mut self) {
        match config::open_in_editor(&self.config_path, self.config.editor.as_deref()) {
            Ok(()) => {
                self.status_notice =
                    Some("Opened config in editor (press r to reload)".to_owned());
            }
            Err(err) => {
                self.status_notice = Some(format!("Editor launch failed: {err}"));
            }
        }
    }

    fn execute_command(&mut self, id: CommandId, window: &mut Window, cx: &mut Context<Self>) {
        self.overlay = ActiveOverlay::None;
        match id {
            CommandId::OpenFile => self.open_file_dialog(window, cx),
            CommandId::RecentDocuments => self.open_recent_picker(),
            CommandId::PreviousDocument => self.switch_to_previous_doc(window, cx),
            CommandId::PrintDocument => self.print_current_doc(),
            CommandId::FitToWidth => self.fit_to_width(),
            CommandId::ZoomIn => self.set_zoom(self.zoom * self.config.zoom_step),
            CommandId::ZoomOut => self.set_zoom(self.zoom / self.config.zoom_step),
            CommandId::ResetZoom => {
                self.set_zoom(self.config.default_zoom);
                self.scroll_x = 0.0;
                self.clamp_scroll();
            }
            CommandId::ToggleDarkMode => {
                self.dark_mode = !self.dark_mode;
                self.status_notice = None;
            }
            CommandId::ScrollDown => self.scroll_by(0.0, self.config.scroll_step_px),
            CommandId::ScrollUp => self.scroll_by(0.0, -self.config.scroll_step_px),
            CommandId::HalfPageDown => {
                let step = self.last_viewport_h * self.config.half_page_factor;
                self.scroll_by(0.0, step);
            }
            CommandId::HalfPageUp => {
                let step = self.last_viewport_h * self.config.half_page_factor;
                self.scroll_by(0.0, -step);
            }
            CommandId::NextPage => {
                if let Some(layout) = self.current_layout() {
                    let current = layout.current_page_at(self.scroll_y, self.last_viewport_h);
                    self.jump_to_page(current + 1);
                }
            }
            CommandId::PreviousPage => {
                if let Some(layout) = self.current_layout() {
                    let current = layout.current_page_at(self.scroll_y, self.last_viewport_h);
                    self.jump_to_page(current.saturating_sub(1));
                }
            }
            CommandId::FirstPage => self.jump_to_page(0),
            CommandId::LastPage => {
                if let Some(doc) = &self.doc {
                    self.jump_to_page(doc.page_count().saturating_sub(1));
                }
            }
            CommandId::TableOfContents => self.open_toc(),
            CommandId::CopySelection => self.copy_selection_to_clipboard(cx),
            CommandId::ClearSelection => {
                self.selection = None;
                self.is_selecting = false;
            }
            CommandId::OpenConfigEditor => self.open_config_in_editor(),
            CommandId::ReloadConfig => self.reload_config(window),
            CommandId::ShowKeybindings => {
                self.overlay = ActiveOverlay::KeybindingsHelp;
                self.status_notice = None;
            }
            CommandId::Quit => {
                self.save_current_position();
                cx.quit();
            }
        }
        cx.notify();
    }

    fn ensure_page_text(&mut self, page_index: usize) -> Option<&PageText> {
        if !self.text_cache.contains_key(&page_index) {
            let doc = self.doc.as_ref()?;
            let extracted = doc.extract_page_text(page_index).ok()?;
            self.text_cache.insert(page_index, extracted);
        }
        self.text_cache.get(&page_index)
    }

    fn page_origin_in_canvas(&self, layout: &DocumentLayout, slot: &PageSlot) -> (f32, f32) {
        let base_y = if layout.total_height < self.last_viewport_h {
            (self.last_viewport_h - layout.total_height) * 0.5
        } else {
            0.0
        };
        let top = base_y + slot.top - self.scroll_y;
        let left = if layout.max_page_width + VIEWPORT_PADDING * 2.0 <= self.last_viewport_w {
            (self.last_viewport_w - slot.width) * 0.5
        } else {
            VIEWPORT_PADDING - self.scroll_x + (layout.max_page_width - slot.width) * 0.5
        };
        (left, top)
    }

    fn hit_test_window_point(&mut self, pos: Point<Pixels>) -> Option<TextPos> {
        let layout = self.current_layout()?;
        if layout.slots.is_empty() {
            return None;
        }

        let mx = f32::from(pos.x);
        let my = f32::from(pos.y).clamp(0.0, self.last_viewport_h);

        let mut chosen: Option<(PageSlot, f32, f32)> = None;
        let mut best_dist = f32::MAX;
        for &slot in &layout.slots {
            let (left, top) = self.page_origin_in_canvas(&layout, &slot);
            let bottom = top + slot.height;
            let dy = if my < top {
                top - my
            } else if my > bottom {
                my - bottom
            } else {
                0.0
            };
            if dy < best_dist {
                best_dist = dy;
                chosen = Some((slot, left, top));
                if dy == 0.0 {
                    break;
                }
            }
        }

        let (slot, page_left, page_top) = chosen?;
        let pt_x = (mx - page_left) / self.zoom.max(0.01);
        let pt_y = (my - page_top) / self.zoom.max(0.01);
        let page_text = self.ensure_page_text(slot.index)?;
        let char_index = page_text.nearest_char_index(pt_x, pt_y)?;
        Some(TextPos {
            page: slot.index,
            char_index,
        })
    }

    fn copy_selection_to_clipboard(&mut self, cx: &mut Context<Self>) {
        let Some(sel) = self.selection else {
            self.status_notice = Some("No text selected".to_owned());
            return;
        };
        let (start, end) = sel.ordered();
        let mut parts = Vec::new();
        for page in start.page..=end.page {
            let Some(page_text) = self.ensure_page_text(page) else {
                continue;
            };
            if let Some((lo, hi)) = sel.page_range(page, page_text.chars.len()) {
                let slice = page_text.extract_slice(lo, hi);
                if !slice.is_empty() {
                    parts.push(slice);
                }
            }
        }
        let joined = parts.join("\n");
        if !joined.is_empty() {
            let count = joined.chars().count();
            cx.write_to_clipboard(ClipboardItem::new_string(joined));
            self.status_notice = Some(format!("Copied {count} chars"));
        }
    }

    fn handle_canvas_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.overlay != ActiveOverlay::None || self.doc.is_none() {
            return;
        }
        let Some(pos) = self.hit_test_window_point(event.position) else {
            self.selection = None;
            self.is_selecting = false;
            cx.notify();
            return;
        };

        if event.click_count >= 3 {
            if let Some(page_text) = self.ensure_page_text(pos.page) {
                let (lo, hi) = page_text.line_bounds(pos.char_index);
                self.selection = Some(TextSelection {
                    anchor: TextPos {
                        page: pos.page,
                        char_index: lo,
                    },
                    focus: TextPos {
                        page: pos.page,
                        char_index: hi,
                    },
                });
            }
            self.is_selecting = false;
            self.selection_dragged = true;
            self.drag_origin = None;
        } else if event.click_count == 2 {
            if let Some(page_text) = self.ensure_page_text(pos.page) {
                let (lo, hi) = page_text.word_bounds(pos.char_index);
                self.selection = Some(TextSelection {
                    anchor: TextPos {
                        page: pos.page,
                        char_index: lo,
                    },
                    focus: TextPos {
                        page: pos.page,
                        char_index: hi,
                    },
                });
            }
            self.is_selecting = false;
            self.selection_dragged = true;
            self.drag_origin = None;
        } else {
            self.selection = Some(TextSelection {
                anchor: pos,
                focus: pos,
            });
            self.is_selecting = true;
            self.selection_dragged = false;
            self.drag_origin = Some(event.position);
        }

        self.status_notice = None;
        cx.notify();
    }

    fn handle_canvas_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.is_selecting || !event.dragging() || self.overlay != ActiveOverlay::None {
            return;
        }

        if let Some(origin) = self.drag_origin {
            let dx = f32::from(event.position.x - origin.x);
            let dy = f32::from(event.position.y - origin.y);
            if dx * dx + dy * dy > 9.0 {
                self.selection_dragged = true;
            }
        }

        if let Some(pos) = self.hit_test_window_point(event.position)
            && let Some(sel) = &mut self.selection
        {
            if pos != sel.anchor {
                self.selection_dragged = true;
            }
            if sel.focus != pos {
                sel.focus = pos;
                cx.notify();
            }
        }
    }

    fn handle_canvas_mouse_up(
        &mut self,
        _event: &MouseUpEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.is_selecting {
            return;
        }
        self.is_selecting = false;
        self.drag_origin = None;

        if !self.selection_dragged
            && let Some(sel) = self.selection
            && sel.anchor == sel.focus
        {
            self.selection = None;
            cx.notify();
        }
    }

    fn handle_picker_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = event.keystroke.key.as_str();
        let key_char = event.keystroke.key_char.as_deref();
        let mods = event.keystroke.modifiers;
        let cmd = mods.platform;

        let visible_paths: Vec<PathBuf> = self
            .history
            .filtered(&self.recent_query)
            .into_iter()
            .take(MAX_PICKER_ROWS)
            .map(|entry| entry.path.clone())
            .collect();
        let len = visible_paths.len();

        match key {
            "escape" => {
                self.overlay = ActiveOverlay::None;
                self.recent_query.clear();
            }
            "enter" => {
                if let Some(path) = visible_paths.get(self.recent_selected).cloned() {
                    self.open_path(&path, window, cx);
                    return;
                }
                self.overlay = ActiveOverlay::None;
            }
            "down" => {
                if len > 0 {
                    self.recent_selected = (self.recent_selected + 1) % len;
                }
            }
            "up" => {
                if len > 0 {
                    self.recent_selected = (self.recent_selected + len - 1) % len;
                }
            }
            "tab" if mods.shift => {
                if len > 0 {
                    self.recent_selected = (self.recent_selected + len - 1) % len;
                }
            }
            "tab" => {
                if len > 0 {
                    self.recent_selected = (self.recent_selected + 1) % len;
                }
            }
            "n" if mods.control => {
                if len > 0 {
                    self.recent_selected = (self.recent_selected + 1) % len;
                }
            }
            "p" if mods.control => {
                if len > 0 {
                    self.recent_selected = (self.recent_selected + len - 1) % len;
                }
            }
            "backspace" => {
                self.recent_query.pop();
                self.recent_selected = 0;
            }
            _ => {
                if !cmd
                    && !mods.control
                    && !mods.alt
                    && let Some(ch) = key_char
                {
                    let mut chars = ch.chars();
                    if let (Some(c), None) = (chars.next(), chars.next())
                        && !c.is_control()
                    {
                        if self.recent_query.is_empty()
                            && ('1'..='9').contains(&c)
                            && let Some(idx) = c.to_digit(10).map(|d| (d - 1) as usize)
                            && let Some(path) = visible_paths.get(idx).cloned()
                        {
                            self.open_path(&path, window, cx);
                            return;
                        }
                        self.recent_query.push(c);
                        self.recent_selected = 0;
                    }
                }
            }
        }
        cx.notify();
    }

    fn handle_command_palette_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = event.keystroke.key.as_str();
        let key_char = event.keystroke.key_char.as_deref();
        let mods = event.keystroke.modifiers;
        let cmd = mods.platform;

        let visible_ids: Vec<CommandId> = commands::filter_commands(&self.command_query)
            .into_iter()
            .take(MAX_PALETTE_ROWS)
            .map(|c| c.id)
            .collect();
        let len = visible_ids.len();

        match key {
            "escape" => {
                self.overlay = ActiveOverlay::None;
                self.command_query.clear();
            }
            "enter" => {
                if let Some(id) = visible_ids.get(self.command_selected).copied() {
                    self.execute_command(id, window, cx);
                    return;
                }
                self.overlay = ActiveOverlay::None;
            }
            "down" => {
                if len > 0 {
                    self.command_selected = (self.command_selected + 1) % len;
                }
            }
            "up" => {
                if len > 0 {
                    self.command_selected = (self.command_selected + len - 1) % len;
                }
            }
            "tab" if mods.shift => {
                if len > 0 {
                    self.command_selected = (self.command_selected + len - 1) % len;
                }
            }
            "tab" => {
                if len > 0 {
                    self.command_selected = (self.command_selected + 1) % len;
                }
            }
            "n" if mods.control => {
                if len > 0 {
                    self.command_selected = (self.command_selected + 1) % len;
                }
            }
            "p" if mods.control => {
                if len > 0 {
                    self.command_selected = (self.command_selected + len - 1) % len;
                }
            }
            "backspace" => {
                self.command_query.pop();
                self.command_selected = 0;
            }
            _ => {
                if !cmd
                    && !mods.control
                    && !mods.alt
                    && let Some(ch) = key_char
                {
                    let mut chars = ch.chars();
                    if let (Some(c), None) = (chars.next(), chars.next())
                        && !c.is_control()
                    {
                        self.command_query.push(c);
                        self.command_selected = 0;
                    }
                }
            }
        }
        cx.notify();
    }

    fn handle_help_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let key = event.keystroke.key.as_str();
        let key_char = event.keystroke.key_char.as_deref();
        let mods = event.keystroke.modifiers;

        if key == "escape"
            || key == "q"
            || key == "?"
            || key_char == Some("?")
            || (key == "/" && mods.shift)
        {
            self.overlay = ActiveOverlay::None;
            cx.notify();
        }
    }

    fn handle_toc_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let key = event.keystroke.key.as_str();
        let key_char = event.keystroke.key_char.as_deref();
        let mods = event.keystroke.modifiers;
        let cmd = mods.platform;

        let filtered: Vec<TocEntry> = self
            .doc
            .as_ref()
            .map(|doc| {
                pdf::filter_toc(doc.toc(), &self.toc_query)
                    .into_iter()
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();
        let len = filtered.len();

        match key {
            "escape" => {
                self.overlay = ActiveOverlay::None;
                self.toc_query.clear();
            }
            "enter" => {
                if let Some(entry) = filtered.get(self.toc_selected.min(len.saturating_sub(1))) {
                    self.jump_to_toc_entry(entry);
                } else {
                    self.overlay = ActiveOverlay::None;
                }
            }
            "down" => {
                if len > 0 {
                    self.toc_selected = (self.toc_selected.min(len - 1) + 1) % len;
                }
            }
            "up" => {
                if len > 0 {
                    self.toc_selected = (self.toc_selected.min(len - 1) + len - 1) % len;
                }
            }
            "tab" if mods.shift => {
                if len > 0 {
                    self.toc_selected = (self.toc_selected.min(len - 1) + len - 1) % len;
                }
            }
            "tab" => {
                if len > 0 {
                    self.toc_selected = (self.toc_selected.min(len - 1) + 1) % len;
                }
            }
            "n" if mods.control => {
                if len > 0 {
                    self.toc_selected = (self.toc_selected.min(len - 1) + 1) % len;
                }
            }
            "p" if mods.control => {
                if len > 0 {
                    self.toc_selected = (self.toc_selected.min(len - 1) + len - 1) % len;
                }
            }
            "pagedown" => {
                if len > 0 {
                    self.toc_selected = (self.toc_selected + 10).min(len - 1);
                }
            }
            "pageup" => {
                self.toc_selected = self.toc_selected.saturating_sub(10);
            }
            "backspace" => {
                self.toc_query.pop();
                self.toc_selected = 0;
            }
            _ => {
                if !cmd
                    && !mods.control
                    && !mods.alt
                    && let Some(ch) = key_char
                {
                    let mut chars = ch.chars();
                    if let (Some(c), None) = (chars.next(), chars.next())
                        && !c.is_control()
                    {
                        self.toc_query.push(c);
                        self.toc_selected = 0;
                    }
                }
            }
        }
        cx.notify();
    }

    fn handle_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = event.keystroke.key.as_str();
        let key_char = event.keystroke.key_char.as_deref();
        let mods = event.keystroke.modifiers;
        let cmd = mods.platform;

        if cmd && !mods.control && !mods.shift {
            match key {
                "h" if mods.alt => {
                    cx.hide_other_apps();
                    return;
                }
                "h" if !mods.alt => {
                    cx.hide();
                    return;
                }
                "m" if !mods.alt => {
                    window.minimize_window();
                    return;
                }
                "w" if !mods.alt => {
                    self.save_current_position();
                    window.remove_window();
                    return;
                }
                "q" if !mods.alt => {
                    self.save_current_position();
                    cx.quit();
                    return;
                }
                _ => {}
            }
        }

        match self.overlay {
            ActiveOverlay::RecentPicker => {
                self.handle_picker_key(event, window, cx);
                return;
            }
            ActiveOverlay::CommandPalette => {
                self.handle_command_palette_key(event, window, cx);
                return;
            }
            ActiveOverlay::KeybindingsHelp => {
                self.handle_help_key(event, cx);
                return;
            }
            ActiveOverlay::TableOfContents => {
                self.handle_toc_key(event, cx);
                return;
            }
            ActiveOverlay::None => {}
        }

        if key == "?" || key_char == Some("?") || (key == "/" && mods.shift && !cmd) {
            self.overlay = ActiveOverlay::KeybindingsHelp;
            self.status_notice = None;
            cx.notify();
            return;
        }

        if key == ":" || key_char == Some(":") || (key == ";" && mods.shift && !cmd) {
            self.open_command_palette();
            cx.notify();
            return;
        }

        if (key.eq_ignore_ascii_case("o") && (mods.shift || cmd)) || key_char == Some("O") {
            self.open_file_dialog(window, cx);
            return;
        }

        let mut handled = true;
        match key {
            "q" if !mods.control && !mods.alt => {
                self.save_current_position();
                cx.quit();
            }
            "escape" if self.selection.is_some() => {
                self.selection = None;
                self.is_selecting = false;
            }
            "c" if cmd && !mods.shift && !mods.control && !mods.alt => {
                self.copy_selection_to_clipboard(cx);
            }
            "y" if !cmd && !mods.control && !mods.alt && self.selection.is_some() => {
                self.copy_selection_to_clipboard(cx);
            }
            "o" if !cmd && !mods.control && !mods.alt => {
                self.open_recent_picker();
            }
            "t" if !cmd && !mods.control && !mods.alt && !mods.shift => {
                self.open_toc();
            }
            "tab" if !cmd && !mods.control && !mods.alt => {
                self.switch_to_previous_doc(window, cx);
                return;
            }
            "j" | "down" if !cmd => {
                self.scroll_by(0.0, self.config.scroll_step_px);
            }
            "k" | "up" if !cmd => {
                self.scroll_by(0.0, -self.config.scroll_step_px);
            }
            "h" if !cmd => {
                self.scroll_by(-self.config.scroll_step_px, 0.0);
            }
            "l" if !cmd => {
                self.scroll_by(self.config.scroll_step_px, 0.0);
            }
            "space" if mods.shift => {
                let step = self.last_viewport_h * self.config.half_page_factor;
                self.scroll_by(0.0, -step);
            }
            "d" | "space" | "pagedown" if !cmd => {
                let step = self.last_viewport_h * self.config.half_page_factor;
                self.scroll_by(0.0, step);
            }
            "u" | "pageup" if !cmd => {
                let step = self.last_viewport_h * self.config.half_page_factor;
                self.scroll_by(0.0, -step);
            }
            "n" | "right" if !cmd => {
                if let Some(layout) = self.current_layout() {
                    let current = layout.current_page_at(self.scroll_y, self.last_viewport_h);
                    self.jump_to_page(current + 1);
                }
            }
            "p" if cmd && !mods.shift && !mods.control && !mods.alt => {
                self.print_current_doc();
            }
            "p" | "left" if !cmd => {
                if let Some(layout) = self.current_layout() {
                    let current = layout.current_page_at(self.scroll_y, self.last_viewport_h);
                    self.jump_to_page(current.saturating_sub(1));
                }
            }
            "g" if mods.shift => {
                if let Some(doc) = &self.doc {
                    self.jump_to_page(doc.page_count().saturating_sub(1));
                }
            }
            "g" | "home" if !cmd => {
                self.jump_to_page(0);
            }
            "end" => {
                if let Some(doc) = &self.doc {
                    self.jump_to_page(doc.page_count().saturating_sub(1));
                }
            }
            "=" if !mods.shift && !cmd && key_char != Some("+") => {
                self.fit_to_width();
            }
            "=" | "+" => {
                self.set_zoom(self.zoom * self.config.zoom_step);
            }
            "-" => {
                self.set_zoom(self.zoom / self.config.zoom_step);
            }
            "0" => {
                self.set_zoom(self.config.default_zoom);
                self.scroll_x = 0.0;
                self.clamp_scroll();
            }
            "i" if !cmd => {
                self.dark_mode = !self.dark_mode;
                self.status_notice = None;
            }
            "r" if cmd && !mods.shift && !mods.control && !mods.alt => {
                self.open_config_in_editor();
            }
            "r" if !cmd => {
                self.reload_config(window);
            }
            _ if key_char == Some("+") => {
                self.set_zoom(self.zoom * self.config.zoom_step);
            }
            _ => {
                handled = false;
            }
        }

        if handled {
            cx.notify();
        }
    }

    fn handle_scroll_wheel(
        &mut self,
        event: &ScrollWheelEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.overlay != ActiveOverlay::None {
            return;
        }

        let delta = event.delta.pixel_delta(px(LINE_SCROLL_PX));
        let dx = f32::from(delta.x);
        let dy = f32::from(delta.y);

        if event.modifiers.platform {
            if dy.abs() > 0.1 {
                let factor = (1.0 + dy * 0.005).clamp(0.8, 1.25);
                self.set_zoom(self.zoom * factor);
                cx.notify();
            }
            return;
        }

        let speed = self.config.wheel_speed;
        self.scroll_by(-dx * speed, -dy * speed);
        cx.notify();
    }

    fn render_recent_picker(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let items: Vec<RecentDoc> = self
            .history
            .filtered(&self.recent_query)
            .into_iter()
            .take(MAX_PICKER_ROWS)
            .cloned()
            .collect();

        let selected = if items.is_empty() {
            0
        } else {
            self.recent_selected.min(items.len() - 1)
        };

        let query_text = if self.recent_query.is_empty() {
            "Filter recent PDFs... (1-9 quick open, Enter open, Esc close)".to_owned()
        } else {
            self.recent_query.clone()
        };
        let query_color = if self.recent_query.is_empty() {
            rgb(0x71717a)
        } else {
            rgb(0xf4f4f5)
        };

        let mut rows = div().flex().flex_col().py_1();
        if items.is_empty() {
            rows = rows.child(
                div()
                    .px_4()
                    .py_4()
                    .text_xs()
                    .text_color(rgb(0x71717a))
                    .child("No matching recent documents"),
            );
        } else {
            for (idx, item) in items.into_iter().enumerate() {
                let is_selected = idx == selected;
                let is_current = self
                    .doc_path
                    .as_ref()
                    .is_some_and(|cur| &item.path == cur);
                let path_for_click = item.path.clone();
                let short_path = history::shorten_path(&item.path);
                let meta = format!(
                    "Page {} / {} · {}%",
                    item.page_index + 1,
                    item.page_count.max(1),
                    (item.zoom * 100.0).round() as u32
                );

                rows = rows.child(
                    div()
                        .id(("recent-doc", idx))
                        .px_3()
                        .py_2()
                        .mx_1()
                        .rounded_md()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_3()
                        .bg(if is_selected {
                            rgb(0x27272a)
                        } else {
                            rgb(0x18181b)
                        })
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |viewer, _event: &MouseDownEvent, window, cx| {
                                viewer.open_path(&path_for_click, window, cx);
                            }),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_3()
                                .min_w_0()
                                .child(
                                    div()
                                        .w(px(20.0))
                                        .h(px(20.0))
                                        .rounded_sm()
                                        .bg(rgb(0x27272a))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .text_xs()
                                        .text_color(rgb(0xa1a1aa))
                                        .child(format!("{}", idx + 1)),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .min_w_0()
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap_2()
                                                .child(
                                                    div()
                                                        .text_sm()
                                                        .font_weight(gpui::FontWeight::MEDIUM)
                                                        .text_color(rgb(0xf4f4f5))
                                                        .child(item.file_name),
                                                )
                                                .when(is_current, |el| {
                                                    el.child(
                                                        div()
                                                            .px_1()
                                                            .rounded_sm()
                                                            .bg(rgb(0x3f3f46))
                                                            .text_xs()
                                                            .text_color(rgb(0xd4d4d8))
                                                            .child("Current"),
                                                    )
                                                }),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(rgb(0x71717a))
                                                .child(short_path),
                                        ),
                                ),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(rgb(0xa1a1aa))
                                .child(meta),
                        ),
                );
            }
        }

        modal_shell(
            660.0,
            "Recent Documents",
            "Tab: quick switch · Shift+O: browse",
            cx.listener(|viewer, _event: &MouseDownEvent, _window, cx| {
                viewer.overlay = ActiveOverlay::None;
                viewer.recent_query.clear();
                cx.notify();
            }),
            div()
                .child(
                    div()
                        .px_4()
                        .py_2()
                        .border_b_1()
                        .border_color(rgb(0x27272a))
                        .text_sm()
                        .text_color(query_color)
                        .child(query_text),
                )
                .child(rows),
        )
    }

    fn render_command_palette(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let items: Vec<&'static CommandSpec> = commands::filter_commands(&self.command_query)
            .into_iter()
            .take(MAX_PALETTE_ROWS)
            .collect();

        let selected = if items.is_empty() {
            0
        } else {
            self.command_selected.min(items.len() - 1)
        };

        let query_is_empty = self.command_query.is_empty();
        let query_text = if query_is_empty {
            "Search commands... (Enter run, Esc close)".to_owned()
        } else {
            self.command_query.clone()
        };
        let query_color = if query_is_empty {
            rgb(0x71717a)
        } else {
            rgb(0xf4f4f5)
        };

        let mut rows = div().flex().flex_col().py_1();
        if items.is_empty() {
            rows = rows.child(
                div()
                    .px_4()
                    .py_4()
                    .text_xs()
                    .text_color(rgb(0x71717a))
                    .child("No matching commands"),
            );
        } else {
            for (idx, cmd) in items.into_iter().enumerate() {
                let is_selected = idx == selected;
                let cmd_id = cmd.id;
                rows = rows.child(
                    div()
                        .id(("cmd-palette", idx))
                        .px_3()
                        .py_2()
                        .mx_1()
                        .rounded_md()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_3()
                        .bg(if is_selected {
                            rgb(0x27272a)
                        } else {
                            rgb(0x18181b)
                        })
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |viewer, _event: &MouseDownEvent, window, cx| {
                                viewer.execute_command(cmd_id, window, cx);
                            }),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(
                                    div()
                                        .text_sm()
                                        .font_weight(gpui::FontWeight::MEDIUM)
                                        .text_color(rgb(0xf4f4f5))
                                        .child(cmd.title),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(rgb(0x71717a))
                                        .child(cmd.category),
                                ),
                        )
                        .child(key_pill(cmd.shortcut)),
                );
            }
        }

        modal_shell(
            620.0,
            "Command Palette",
            "Up/Down navigate · Enter run · Esc close",
            cx.listener(|viewer, _event: &MouseDownEvent, _window, cx| {
                viewer.overlay = ActiveOverlay::None;
                viewer.command_query.clear();
                cx.notify();
            }),
            div()
                .child(
                    div()
                        .px_4()
                        .py_2()
                        .border_b_1()
                        .border_color(rgb(0x27272a))
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .text_sm()
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(rgb(0x60a5fa))
                                .child(":"),
                        )
                        .child(div().text_sm().text_color(query_color).child(query_text)),
                )
                .child(rows),
        )
    }

    fn render_keybindings_help(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let categories = ["Documents", "Navigation", "View", "Selection", "App"];
        let mut columns_left = div().flex().flex_col().gap_4().flex_1();
        let mut columns_right = div().flex().flex_col().gap_4().flex_1();

        for (cat_idx, category) in categories.iter().enumerate() {
            let mut section = div().flex().flex_col().gap_1().child(
                div()
                    .text_xs()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(rgb(0x60a5fa))
                    .pb_1()
                    .child(*category),
            );

            for cmd in commands::COMMANDS.iter().filter(|c| c.category == *category) {
                section = section.child(shortcut_row(cmd.title, cmd.shortcut));
            }

            if *category == "App" {
                section = section.child(shortcut_row("Command Palette", ":"));
            }
            if *category == "Selection" {
                section = section.child(shortcut_row("Select Text / Word / Line", "Drag / 2x / 3x"));
            }
            if *category == "View" {
                section = section.child(shortcut_row("Smooth Pan / Zoom", "Scroll / Cmd+Scroll"));
            }

            if cat_idx < 2 {
                columns_left = columns_left.child(section);
            } else {
                columns_right = columns_right.child(section);
            }
        }

        modal_shell(
            680.0,
            "Keyboard Shortcuts",
            "Press : for Command Palette · Esc or ? to close",
            cx.listener(|viewer, _event: &MouseDownEvent, _window, cx| {
                viewer.overlay = ActiveOverlay::None;
                cx.notify();
            }),
            div()
                .p_4()
                .flex()
                .gap_6()
                .child(columns_left)
                .child(columns_right),
        )
    }

    fn render_toc(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let all_toc = self.doc.as_ref().map(|d| d.toc()).unwrap_or(&[]);
        let items: Vec<TocEntry> = pdf::filter_toc(all_toc, &self.toc_query)
            .into_iter()
            .cloned()
            .collect();

        let selected = if items.is_empty() {
            0
        } else {
            self.toc_selected.min(items.len() - 1)
        };

        let header_hint = if items.is_empty() {
            "Esc close".to_owned()
        } else {
            format!("{} / {} · Enter jump · Esc close", selected + 1, items.len())
        };

        let query_is_empty = self.toc_query.is_empty();
        let query_text = if query_is_empty {
            "Filter headings... (Enter jump, Esc close)".to_owned()
        } else {
            self.toc_query.clone()
        };
        let query_color = if query_is_empty {
            rgb(0x71717a)
        } else {
            rgb(0xf4f4f5)
        };

        let mut rows = div().flex().flex_col().py_1();
        if all_toc.is_empty() {
            rows = rows.child(
                div()
                    .px_4()
                    .py_4()
                    .text_xs()
                    .text_color(rgb(0x71717a))
                    .child("This PDF has no table of contents"),
            );
        } else if items.is_empty() {
            rows = rows.child(
                div()
                    .px_4()
                    .py_4()
                    .text_xs()
                    .text_color(rgb(0x71717a))
                    .child("No matching headings"),
            );
        } else {
            let half = MAX_TOC_ROWS / 2;
            let start = selected
                .saturating_sub(half)
                .min(items.len().saturating_sub(MAX_TOC_ROWS));
            let end = (start + MAX_TOC_ROWS).min(items.len());

            for (offset, entry) in items[start..end].iter().enumerate() {
                let idx = start + offset;
                let is_selected = idx == selected;
                let indent_px = (entry.depth.min(5) as f32) * 16.0;
                let page_label = entry
                    .page_index
                    .map(|p| format!("p. {}", p + 1))
                    .unwrap_or_default();
                let entry_for_click = entry.clone();

                rows = rows.child(
                    div()
                        .id(("toc-row", idx))
                        .px_3()
                        .py(px(6.0))
                        .mx_1()
                        .rounded_md()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_3()
                        .bg(if is_selected {
                            rgb(0x27272a)
                        } else {
                            rgb(0x18181b)
                        })
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |viewer, _event: &MouseDownEvent, _window, cx| {
                                viewer.jump_to_toc_entry(&entry_for_click);
                                cx.notify();
                            }),
                        )
                        .child(
                            div()
                                .pl(px(indent_px))
                                .text_xs()
                                .font_weight(if entry.depth == 0 {
                                    gpui::FontWeight::SEMIBOLD
                                } else {
                                    gpui::FontWeight::NORMAL
                                })
                                .text_color(if entry.depth == 0 {
                                    rgb(0xf4f4f5)
                                } else {
                                    rgb(0xd4d4d8)
                                })
                                .child(entry.title.clone()),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(rgb(0x71717a))
                                .child(page_label),
                        ),
                );
            }
        }

        modal_shell(
            680.0,
            "Table of Contents",
            header_hint,
            cx.listener(|viewer, _event: &MouseDownEvent, _window, cx| {
                viewer.overlay = ActiveOverlay::None;
                viewer.toc_query.clear();
                cx.notify();
            }),
            div()
                .child(
                    div()
                        .px_4()
                        .py_2()
                        .border_b_1()
                        .border_color(rgb(0x27272a))
                        .text_sm()
                        .text_color(query_color)
                        .child(query_text),
                )
                .child(rows),
        )
    }
}

fn key_pill(label: &str) -> impl IntoElement {
    div()
        .px_2()
        .py(px(2.0))
        .rounded_sm()
        .bg(rgb(0x27272a))
        .text_xs()
        .text_color(rgb(0xd4d4d8))
        .child(label.to_owned())
}

fn shortcut_row(title: &str, shortcut: &str) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap_3()
        .py(px(2.0))
        .child(
            div()
                .text_xs()
                .text_color(rgb(0xe4e4e7))
                .child(title.to_owned()),
        )
        .child(key_pill(shortcut))
}

fn modal_shell(
    width_px: f32,
    title: impl Into<gpui::SharedString>,
    hint: impl Into<gpui::SharedString>,
    on_outside: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    body: impl IntoElement,
) -> impl IntoElement {
    let title = title.into();
    let hint = hint.into();
    div()
        .absolute()
        .inset_0()
        .bg(rgba(0x00000099))
        .flex()
        .items_start()
        .justify_center()
        .pt(px(72.0))
        .child(
            div()
                .w(px(width_px))
                .bg(rgb(0x18181b))
                .border_1()
                .border_color(rgb(0x27272a))
                .rounded_lg()
                .shadow_xl()
                .overflow_hidden()
                .on_mouse_down_out(on_outside)
                .child(
                    div()
                        .px_4()
                        .py_2()
                        .bg(rgb(0x111113))
                        .border_b_1()
                        .border_color(rgb(0x27272a))
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_xs()
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(rgb(0xe4e4e7))
                                .child(title),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(rgb(0x71717a))
                                .child(hint),
                        ),
                )
                .child(body),
        )
}

impl Render for PdfViewer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let viewport = window.viewport_size();
        self.last_viewport_w = f32::from(viewport.width).max(100.0);
        self.last_viewport_h = f32::from(viewport.height).max(100.0);
        self.clamp_scroll();

        let scale = window.scale_factor().max(1.0);
        let snap = |v: f32| (v * scale).round() / scale;

        let dark_mode = self.dark_mode;
        let palette = self.config.dark_palette();
        let page_bg = if dark_mode {
            rgb(((u32::from(palette.bg[0])) << 16)
                | ((u32::from(palette.bg[1])) << 8)
                | u32::from(palette.bg[2]))
        } else {
            rgb(0xffffff)
        };

        let mut canvas = div()
            .relative()
            .size_full()
            .overflow_hidden()
            .on_mouse_down(MouseButton::Left, cx.listener(Self::handle_canvas_mouse_down))
            .on_mouse_move(cx.listener(Self::handle_canvas_mouse_move))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::handle_canvas_mouse_up));

        let highlight_color = if dark_mode {
            rgba(0x60a5fa55)
        } else {
            rgba(0x3b82f655)
        };

        let (page_num, total_pages) = if let Some(layout) = self.current_layout() {
            let current = layout.current_page_at(self.scroll_y, self.last_viewport_h);
            let total = layout.slots.len();
            let visible_range =
                layout.visible_pages(self.scroll_y, self.last_viewport_h, OVERSCAN_PX);
            for idx in visible_range {
                let slot = layout.slots[idx];
                let (raw_left, raw_top) = self.page_origin_in_canvas(&layout, &slot);
                let left = snap(raw_left);
                let top = snap(raw_top);

                let rendered = self.get_or_render_page(slot.index, slot.width, window);
                let page_surface = match rendered {
                    Ok(image) => {
                        let img_px = image.size(0);
                        let display_w = img_px.width.0 as f32 / scale;
                        let display_h = img_px.height.0 as f32 / scale;
                        let page_dims = self.doc.as_ref().and_then(|d| d.pages().get(slot.index)).copied();
                        let selection_snapshot = self.selection;
                        let mut highlights = Vec::new();
                        if let (Some(sel), Some(dims)) = (selection_snapshot, page_dims)
                            && let Some(page_text) = self.ensure_page_text(slot.index)
                            && let Some((lo, hi)) = sel.page_range(slot.index, page_text.chars.len())
                        {
                            let sx = display_w / dims.width_pt.max(1.0);
                            let sy = display_h / dims.height_pt.max(1.0);
                            for rect in page_text.highlight_rects(lo, hi) {
                                highlights.push(
                                    div()
                                        .absolute()
                                        .left(px(rect.left * sx))
                                        .top(px(rect.top * sy))
                                        .w(px((rect.width * sx).max(2.0)))
                                        .h(px((rect.height * sy).max(2.0)))
                                        .bg(highlight_color),
                                );
                            }
                        }

                        div()
                            .absolute()
                            .left(px(left))
                            .top(px(top))
                            .w(px(display_w))
                            .h(px(display_h))
                            .cursor(CursorStyle::IBeam)
                            .bg(page_bg)
                            .shadow_lg()
                            .child(img(image).w(px(display_w)).h(px(display_h)))
                            .children(highlights)
                    }
                    Err(err) => div()
                        .absolute()
                        .left(px(left))
                        .top(px(top))
                        .w(px(slot.width))
                        .h(px(slot.height))
                        .bg(page_bg)
                        .shadow_lg()
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_sm()
                        .text_color(rgb(0xf87171))
                        .child(err),
                };

                canvas = canvas.child(page_surface);
            }

            (current + 1, total)
        } else {
            canvas = canvas.child(
                div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap_2()
                    .child(
                        div()
                            .text_base()
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(rgb(0xe4e4e7))
                            .child("No document open"),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(0xa1a1aa))
                            .child("Shift+O to open · : commands · ? shortcuts"),
                    ),
            );
            (0, 0)
        };

        if total_pages > 0 || self.status_notice.is_some() {
            canvas = canvas.child(
                div()
                    .absolute()
                    .bottom(px(14.0))
                    .left(px(14.0))
                    .flex()
                    .items_center()
                    .gap_2()
                    .when(total_pages > 0, |el| {
                        el.child(
                            div()
                                .px_2()
                                .py_1()
                                .rounded_md()
                                .bg(rgba(0x111113d8))
                                .border_1()
                                .border_color(rgb(0x27272a))
                                .text_xs()
                                .text_color(rgb(0xe4e4e7))
                                .child(format!("{page_num} / {total_pages}")),
                        )
                    })
                    .when_some(self.status_notice.clone(), |el, notice| {
                        el.child(
                            div()
                                .px_2()
                                .py_1()
                                .rounded_md()
                                .bg(rgba(0x111113d8))
                                .border_1()
                                .border_color(rgb(0x27272a))
                                .text_xs()
                                .text_color(rgb(0xfbbf24))
                                .child(notice),
                        )
                    }),
            );
        }

        match self.overlay {
            ActiveOverlay::RecentPicker => {
                canvas = canvas.child(self.render_recent_picker(cx));
            }
            ActiveOverlay::CommandPalette => {
                canvas = canvas.child(self.render_command_palette(cx));
            }
            ActiveOverlay::KeybindingsHelp => {
                canvas = canvas.child(self.render_keybindings_help(cx));
            }
            ActiveOverlay::TableOfContents => {
                canvas = canvas.child(self.render_toc(cx));
            }
            ActiveOverlay::None => {}
        }

        div()
            .id("pdf-viewer-root")
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(|v, _: &MenuOpenFile, w, cx| v.execute_command(CommandId::OpenFile, w, cx)))
            .on_action(cx.listener(|v, _: &MenuRecentDocuments, w, cx| v.execute_command(CommandId::RecentDocuments, w, cx)))
            .on_action(cx.listener(|v, _: &MenuPreviousDocument, w, cx| v.execute_command(CommandId::PreviousDocument, w, cx)))
            .on_action(cx.listener(|v, _: &MenuPrint, w, cx| v.execute_command(CommandId::PrintDocument, w, cx)))
            .on_action(cx.listener(|v, _: &MenuCopy, w, cx| v.execute_command(CommandId::CopySelection, w, cx)))
            .on_action(cx.listener(|v, _: &MenuFitToWidth, w, cx| v.execute_command(CommandId::FitToWidth, w, cx)))
            .on_action(cx.listener(|v, _: &MenuZoomIn, w, cx| v.execute_command(CommandId::ZoomIn, w, cx)))
            .on_action(cx.listener(|v, _: &MenuZoomOut, w, cx| v.execute_command(CommandId::ZoomOut, w, cx)))
            .on_action(cx.listener(|v, _: &MenuResetZoom, w, cx| v.execute_command(CommandId::ResetZoom, w, cx)))
            .on_action(cx.listener(|v, _: &MenuToggleDarkMode, w, cx| v.execute_command(CommandId::ToggleDarkMode, w, cx)))
            .on_action(cx.listener(|v, _: &MenuTableOfContents, w, cx| v.execute_command(CommandId::TableOfContents, w, cx)))
            .on_action(cx.listener(|v, _: &MenuCommandPalette, _w, cx| {
                v.open_command_palette();
                cx.notify();
            }))
            .on_action(cx.listener(|v, _: &MenuShortcuts, w, cx| v.execute_command(CommandId::ShowKeybindings, w, cx)))
            .on_action(cx.listener(|v, _: &MenuEditConfig, w, cx| v.execute_command(CommandId::OpenConfigEditor, w, cx)))
            .on_action(cx.listener(|v, _: &MenuReloadConfig, w, cx| v.execute_command(CommandId::ReloadConfig, w, cx)))
            .on_action(cx.listener(|_v, _: &MenuMinimize, w, _cx| w.minimize_window()))
            .on_action(cx.listener(|v, _: &MenuCloseWindow, w, _cx| {
                v.save_current_position();
                w.remove_window();
            }))
            .on_action(cx.listener(|v, _: &MenuQuit, w, cx| v.execute_command(CommandId::Quit, w, cx)))
            .on_key_down(cx.listener(Self::handle_key_down))
            .on_scroll_wheel(cx.listener(Self::handle_scroll_wheel))
            .size_full()
            .bg(rgb(0x18181b))
            .text_color(rgb(0xe4e4e7))
            .child(canvas)
    }
}

fn build_app_menus() -> Vec<Menu> {
    vec![
        Menu {
            name: "NewPdf".into(),
            items: vec![
                MenuItem::action("Edit Configuration...", MenuEditConfig),
                MenuItem::action("Reload Configuration", MenuReloadConfig),
                MenuItem::separator(),
                MenuItem::os_submenu("Services", SystemMenuType::Services),
                MenuItem::separator(),
                MenuItem::action("Hide NewPdf", MenuHide),
                MenuItem::action("Hide Others", MenuHideOthers),
                MenuItem::action("Show All", MenuShowAll),
                MenuItem::separator(),
                MenuItem::action("Quit NewPdf", MenuQuit),
            ],
        },
        Menu {
            name: "File".into(),
            items: vec![
                MenuItem::action("Open...", MenuOpenFile),
                MenuItem::action("Recent Documents...", MenuRecentDocuments),
                MenuItem::action("Previous Document", MenuPreviousDocument),
                MenuItem::separator(),
                MenuItem::action("Print...", MenuPrint),
            ],
        },
        Menu {
            name: "Edit".into(),
            items: vec![MenuItem::action("Copy", MenuCopy)],
        },
        Menu {
            name: "View".into(),
            items: vec![
                MenuItem::action("Fit Page to Width", MenuFitToWidth),
                MenuItem::action("Zoom In", MenuZoomIn),
                MenuItem::action("Zoom Out", MenuZoomOut),
                MenuItem::action("Reset Zoom", MenuResetZoom),
                MenuItem::separator(),
                MenuItem::action("Toggle Dark Mode", MenuToggleDarkMode),
                MenuItem::separator(),
                MenuItem::action("Table of Contents...", MenuTableOfContents),
                MenuItem::action("Command Palette...", MenuCommandPalette),
            ],
        },
        Menu {
            name: "Window".into(),
            items: vec![
                MenuItem::action("Minimize", MenuMinimize),
                MenuItem::action("Close Window", MenuCloseWindow),
            ],
        },
        Menu {
            name: "Help".into(),
            items: vec![MenuItem::action("Keyboard Shortcuts", MenuShortcuts)],
        },
    ]
}

/// Launches the main GPUI window with the configured preferences and optional initial document.
pub fn run_app(launch: ViewerLaunch) {
    let win_w = launch.config.window_width;
    let win_h = launch.config.window_height;

    let app = gpui::Application::new();
    let (open_tx, open_rx) = async_channel::unbounded::<PathBuf>();
    app.on_open_urls(move |urls| {
        for url in urls {
            if let Some(path) = history::file_url_to_path(&url) {
                let _ = open_tx.try_send(path);
            }
        }
    });

    app.run(move |cx: &mut App| {
        cx.on_action(|_: &MenuHide, cx| {
            cx.hide();
        });
        cx.on_action(|_: &MenuHideOthers, cx| {
            cx.hide_other_apps();
        });
        cx.on_action(|_: &MenuShowAll, cx| {
            cx.unhide_other_apps();
        });
        cx.on_action(|_: &MenuQuit, cx| {
            cx.quit();
        });
        cx.set_menus(build_app_menus());

        cx.on_window_closed(|cx| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();

        let bounds = gpui::Bounds::centered(None, gpui::size(px(win_w), px(win_h)), cx);
        let title = match &launch.file_name {
            Some(name) => format!("NewPdf — {name}"),
            None => "NewPdf".to_owned(),
        };

        let options = gpui::WindowOptions {
            window_bounds: Some(gpui::WindowBounds::Windowed(bounds)),
            titlebar: Some(gpui::TitlebarOptions {
                title: Some(title.into()),
                ..Default::default()
            }),
            focus: true,
            ..Default::default()
        };

        let window_handle = cx
            .open_window(options, move |window, cx| {
                cx.new(|cx| PdfViewer::new(launch, window, cx))
            })
            .expect("Failed to open GPUI window");

        cx.spawn(async move |cx| {
            while let Ok(path) = open_rx.recv().await {
                let _ = window_handle.update(cx, |viewer, window, cx| {
                    viewer.open_path(&path, window, cx);
                });
                let _ = cx.update(|app| app.activate(true));
            }
        })
        .detach();

        cx.activate(true);
        crate::print::set_app_icon_png(include_bytes!("../assets/icon.png"));
    });
}
