use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context, Result, bail};
use gpui::RenderImage;
use image::{Frame, RgbaImage};
use pdfium_render::prelude::*;
use smallvec::SmallVec;

use crate::config::DarkPalette;
use crate::text::{PageChar, PageText};

const MIN_RENDER_WIDTH_PX: u32 = 200;
const MAX_RENDER_WIDTH_PX: u32 = 8192;

/// Loads a PDFium instance (automatically destroyed on drop).
pub fn create_pdfium() -> Result<Pdfium> {
    let bindings = bind_pdfium_library()?;
    Ok(Pdfium::new(bindings))
}

fn bind_pdfium_library() -> Result<Box<dyn PdfiumLibraryBindings>> {
    let mut candidate_dirs: Vec<PathBuf> = Vec::new();

    if let Some(env_path) = std::env::var_os("PDFIUM_LIB_PATH") {
        let p = PathBuf::from(env_path);
        if p.is_file() {
            if let Ok(bindings) = Pdfium::bind_to_library(&p) {
                return Ok(bindings);
            }
        } else {
            candidate_dirs.push(p);
        }
    }

    candidate_dirs.push(PathBuf::from("vendor/pdfium/lib"));

    if let Ok(exe_path) = std::env::current_exe()
        && let Some(exe_dir) = exe_path.parent()
    {
        candidate_dirs.push(exe_dir.join("vendor/pdfium/lib"));
        candidate_dirs.push(exe_dir.join("../Resources/lib"));
    }

    for dir in &candidate_dirs {
        let lib_name = Pdfium::pdfium_platform_library_name_at_path(dir);
        if let Ok(bindings) = Pdfium::bind_to_library(&lib_name) {
            return Ok(bindings);
        }
    }

    Pdfium::bind_to_system_library().with_context(|| {
        "Unable to load libpdfium.dylib (run `./scripts/fetch-pdfium.sh` or set `PDFIUM_LIB_PATH`)"
    })
}

/// Logical page dimensions in PDF points (1 pt = 1/72 inch).
#[derive(Clone, Copy, Debug)]
pub struct PageDimensions {
    pub width_pt: f32,
    pub height_pt: f32,
}

/// Rasterized page bitmap ready for GPUI (BGRA byte order).
pub struct RenderedBitmap {
    pub width: u32,
    pub height: u32,
    bgra_image: RgbaImage,
}

impl RenderedBitmap {
    /// Returns raw pixels in BGRA order (4 bytes per pixel).
    #[cfg(test)]
    pub fn as_bgra_bytes(&self) -> &[u8] {
        self.bgra_image.as_raw()
    }

    /// Converts the rasterized bitmap into a GPUI `RenderImage`.
    pub fn to_render_image(&self) -> Arc<RenderImage> {
        let frame = Frame::new(self.bgra_image.clone());
        let frames: SmallVec<[Frame; 1]> = SmallVec::from_buf([frame]);
        Arc::new(RenderImage::new(frames))
    }
}

/// Single entry in a PDF's hierarchical table of contents (outline/bookmarks).
#[derive(Clone, Debug, PartialEq)]
pub struct TocEntry {
    pub title: String,
    pub depth: usize,
    pub page_index: Option<usize>,
    pub y_offset_pt: Option<f32>,
}

/// Filters TOC entries by whitespace-separated case-insensitive tokens on `title`.
pub fn filter_toc<'a>(entries: &'a [TocEntry], query: &str) -> Vec<&'a TocEntry> {
    let tokens: Vec<String> = query
        .split_whitespace()
        .map(|t| t.to_ascii_lowercase())
        .collect();

    entries
        .iter()
        .filter(|entry| {
            if tokens.is_empty() {
                return true;
            }
            let title = entry.title.to_ascii_lowercase();
            tokens.iter().all(|tok| title.contains(tok))
        })
        .collect()
}

/// Open PDFium document with cached page dimensions and table of contents.
pub struct PdfDoc<'a> {
    doc: PdfDocument<'a>,
    pages: Vec<PageDimensions>,
    toc: Vec<TocEntry>,
}

impl<'a> PdfDoc<'a> {
    /// Opens a PDF file and preloads page count and dimensions.
    pub fn open(pdfium: &'a Pdfium, path: &Path) -> Result<Self> {
        let doc = pdfium
            .load_pdf_from_file(path, None)
            .with_context(|| format!("Failed to open PDF: {}", path.display()))?;

        let count = doc.pages().len();
        if count == 0 {
            bail!("PDF document contains no pages: {}", path.display());
        }

        let mut pages = Vec::with_capacity(count as usize);
        for page in doc.pages().iter() {
            pages.push(PageDimensions {
                width_pt: page.width().value,
                height_pt: page.height().value,
            });
        }

        let toc = extract_toc(&doc, &pages);

        Ok(Self { doc, pages, toc })
    }

    /// Extracted hierarchical table of contents for this document.
    pub fn toc(&self) -> &[TocEntry] {
        &self.toc
    }

    /// Total number of pages in the document.
    pub fn page_count(&self) -> usize {
        self.pages.len()
    }

    /// Cached dimensions for all pages.
    pub fn pages(&self) -> &[PageDimensions] {
        &self.pages
    }

    /// Logical dimensions in PDF points for the given page index.
    #[cfg(test)]
    pub fn page_dimensions(&self, page_index: usize) -> Option<PageDimensions> {
        self.pages.get(page_index).copied()
    }

    /// Rasterizes a page into BGRA format for GPUI with optional Sioyek-style dark palette.
    pub fn render_page_bgra(
        &self,
        page_index: usize,
        target_width_px: u32,
        dark_palette: Option<DarkPalette>,
        lcd_text: bool,
    ) -> Result<RenderedBitmap> {
        if page_index >= self.pages.len() {
            bail!(
                "Page index out of bounds: {} (total {})",
                page_index,
                self.pages.len()
            );
        }

        let clamped_width = target_width_px.clamp(MIN_RENDER_WIDTH_PX, MAX_RENDER_WIDTH_PX);
        let page = self
            .doc
            .pages()
            .get(page_index as u16)
            .with_context(|| format!("Unable to access page {page_index}"))?;

        let config = PdfRenderConfig::new()
            .set_target_width(clamped_width as i32)
            .render_form_data(true)
            .use_lcd_text_rendering(lcd_text);

        let bitmap = page
            .render_with_config(&config)
            .with_context(|| format!("Failed to render page {page_index}"))?;

        let mut rgba = bitmap.as_image().into_rgba8();
        let (width, height) = rgba.dimensions();

        for px in rgba.as_flat_samples_mut().samples.as_chunks_mut::<4>().0 {
            if let Some(palette) = dark_palette {
                px[0] = map_dark_channel(px[0], palette.bg[0], palette.fg[0]);
                px[1] = map_dark_channel(px[1], palette.bg[1], palette.fg[1]);
                px[2] = map_dark_channel(px[2], palette.bg[2], palette.fg[2]);
            }
            // GPUI RenderImage expects BGRA byte order inside image::RgbaImage.
            px.swap(0, 2);
        }

        Ok(RenderedBitmap {
            width,
            height,
            bgra_image: rgba,
        })
    }

    /// Extracts character text and top-down PDF point bounds for the given page.
    pub fn extract_page_text(&self, page_index: usize) -> Result<PageText> {
        let dims = self
            .pages
            .get(page_index)
            .copied()
            .with_context(|| format!("Page index out of bounds: {page_index}"))?;
        let page = self
            .doc
            .pages()
            .get(page_index as u16)
            .with_context(|| format!("Unable to access page {page_index}"))?;
        let text = page
            .text()
            .with_context(|| format!("Unable to extract text from page {page_index}"))?;

        let page_h = dims.height_pt;
        let mut chars = Vec::new();
        for item in text.chars().iter() {
            let Some(ch) = item.unicode_char() else {
                continue;
            };
            let Ok(rect) = item.loose_bounds().or_else(|_| item.tight_bounds()) else {
                continue;
            };
            let left = rect.left().value.min(rect.right().value);
            let right = rect.left().value.max(rect.right().value);
            let pdf_top = rect.top().value.max(rect.bottom().value);
            let pdf_bottom = rect.top().value.min(rect.bottom().value);
            let top = (page_h - pdf_top).clamp(0.0, page_h);
            let bottom = (page_h - pdf_bottom).clamp(0.0, page_h);
            chars.push(PageChar {
                ch,
                left,
                top,
                right,
                bottom,
            });
        }

        Ok(PageText { chars })
    }
}

#[inline]
fn map_dark_channel(value: u8, bg: u8, fg: u8) -> u8 {
    let inv = 255_i32 - i32::from(value);
    let bg = i32::from(bg);
    let fg = i32::from(fg);
    (bg + (inv * (fg - bg)) / 255).clamp(0, 255) as u8
}

fn extract_toc(doc: &PdfDocument<'_>, pages: &[PageDimensions]) -> Vec<TocEntry> {
    const MAX_TOC_ENTRIES: usize = 10_000;
    const MAX_TOC_DEPTH: usize = 24;

    let mut out = Vec::new();
    let Some(first) = doc.bookmarks().root() else {
        return out;
    };

    let mut current = Some(first);
    while let Some(bookmark) = current {
        collect_bookmark_tree(
            &bookmark,
            0,
            pages,
            MAX_TOC_ENTRIES,
            MAX_TOC_DEPTH,
            &mut out,
        );
        if out.len() >= MAX_TOC_ENTRIES {
            break;
        }
        current = bookmark.next_sibling();
    }
    out
}

fn collect_bookmark_tree(
    bookmark: &PdfBookmark<'_>,
    depth: usize,
    pages: &[PageDimensions],
    max_entries: usize,
    max_depth: usize,
    out: &mut Vec<TocEntry>,
) {
    if out.len() >= max_entries || depth > max_depth {
        return;
    }

    let title = bookmark
        .title()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Untitled".to_owned());

    let (page_index, y_offset_pt) = resolve_bookmark_target(bookmark, pages);
    out.push(TocEntry {
        title,
        depth,
        page_index,
        y_offset_pt,
    });

    if depth < max_depth {
        let mut child = bookmark.first_child();
        while let Some(node) = child {
            collect_bookmark_tree(&node, depth + 1, pages, max_entries, max_depth, out);
            if out.len() >= max_entries {
                break;
            }
            child = node.next_sibling();
        }
    }
}

fn resolve_bookmark_target(
    bookmark: &PdfBookmark<'_>,
    pages: &[PageDimensions],
) -> (Option<usize>, Option<f32>) {
    if let Some(dest) = bookmark.destination() {
        return extract_dest_target(&dest, pages);
    }

    if let Some(action) = bookmark.action()
        && let Some(local) = action.as_local_destination_action()
        && let Ok(dest) = local.destination()
    {
        return extract_dest_target(&dest, pages);
    }

    (None, None)
}

fn extract_dest_target(
    dest: &PdfDestination<'_>,
    pages: &[PageDimensions],
) -> (Option<usize>, Option<f32>) {
    let Ok(page_idx) = dest.page_index() else {
        return (None, None);
    };
    let page_idx = page_idx as usize;
    let Some(page_dims) = pages.get(page_idx) else {
        return (None, None);
    };

    let y_pdf = match dest.view_settings() {
        Ok(PdfDestinationViewSettings::SpecificCoordinatesAndZoom(_, Some(y), _))
        | Ok(PdfDestinationViewSettings::FitPageHorizontallyToWindow(Some(y)))
        | Ok(PdfDestinationViewSettings::FitBoundsHorizontallyToWindow(Some(y))) => Some(y.value),
        Ok(PdfDestinationViewSettings::FitPageToRectangle(rect)) => Some(rect.top().value),
        _ => None,
    };

    let y_top_down = y_pdf.map(|y| (page_dims.height_pt - y).clamp(0.0, page_dims.height_pt));
    (Some(page_idx), y_top_down)
}

/// Cache key for a rendered page at a given width and theme.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PageCacheKey {
    pub page_index: usize,
    pub target_width_px: u32,
    pub dark_palette: Option<DarkPalette>,
    pub lcd_text: bool,
}

/// Bounded LRU cache of rasterized GPUI page images.
pub struct PageCache {
    capacity: usize,
    entries: VecDeque<(PageCacheKey, Arc<RenderImage>)>,
}

impl PageCache {
    /// Creates a new page cache with at least 4 slots.
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity: capacity.max(4),
            entries: VecDeque::new(),
        }
    }

    /// Updates capacity and returns any evicted images for GPU texture cleanup.
    pub fn set_capacity(&mut self, capacity: usize) -> Vec<Arc<RenderImage>> {
        self.capacity = capacity.max(4);
        let mut evicted = Vec::new();
        while self.entries.len() > self.capacity {
            if let Some((_, img)) = self.entries.pop_front() {
                evicted.push(img);
            }
        }
        evicted
    }

    /// Removes all cached entries and returns them for GPU texture cleanup.
    pub fn clear(&mut self) -> Vec<Arc<RenderImage>> {
        self.entries.drain(..).map(|(_, img)| img).collect()
    }

    /// Retrieves a cached image and moves it to the most-recently-used position.
    pub fn get(&mut self, key: PageCacheKey) -> Option<Arc<RenderImage>> {
        let pos = self.entries.iter().position(|(k, _)| *k == key)?;
        let entry = self.entries.remove(pos)?;
        let img = entry.1.clone();
        self.entries.push_back(entry);
        Some(img)
    }

    /// Inserts an image and returns an evicted image if capacity was exceeded.
    pub fn insert(&mut self, key: PageCacheKey, image: Arc<RenderImage>) -> Option<Arc<RenderImage>> {
        if let Some(pos) = self.entries.iter().position(|(k, _)| *k == key) {
            self.entries.remove(pos);
        }
        self.entries.push_back((key, image));

        if self.entries.len() > self.capacity {
            self.entries.pop_front().map(|(_, evicted)| evicted)
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn demo_pdf_path() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("samples/demo.pdf")
    }

    #[test]
    fn opens_demo_pdf_and_counts_pages() {
        let pdfium = create_pdfium().expect("PDFium should load");
        let doc = PdfDoc::open(&pdfium, &demo_pdf_path()).expect("demo.pdf should open");
        assert_eq!(doc.page_count(), 3);
        let dims = doc.page_dimensions(0).expect("page 0 dimensions");
        assert!((dims.width_pt - 612.0).abs() < 1.0);
        assert!((dims.height_pt - 792.0).abs() < 1.0);
    }

    #[test]
    fn renders_page_with_correct_bgra_channels() {
        let pdfium = create_pdfium().expect("PDFium should load");
        let doc = PdfDoc::open(&pdfium, &demo_pdf_path()).expect("demo.pdf should open");
        let rendered = doc
            .render_page_bgra(0, 612, None, false)
            .expect("page 0 render should succeed");
        assert_eq!(rendered.width, 612);
        assert!(rendered.height > 700);

        // Blue rectangle in demo.pdf: x=[72, 272], y_pdf=[500, 620] => y_img~[172, 292].
        let bytes = rendered.as_bgra_bytes();
        let idx = ((230 * rendered.width + 150) * 4) as usize;
        let b = bytes[idx];
        let g = bytes[idx + 1];
        let r = bytes[idx + 2];
        let a = bytes[idx + 3];
        assert_eq!(a, 255);
        assert!(
            b > 200 && r < 60 && b > r,
            "Expected blue BGRA (B>200, R<60), got B={b} G={g} R={r}"
        );
    }

    #[test]
    fn dark_mode_inverts_white_background() {
        let pdfium = create_pdfium().expect("PDFium should load");
        let doc = PdfDoc::open(&pdfium, &demo_pdf_path()).expect("demo.pdf should open");
        let light = doc
            .render_page_bgra(0, 612, None, false)
            .expect("light render should succeed");
        let dark = doc
            .render_page_bgra(0, 612, Some(DarkPalette::default()), false)
            .expect("dark render should succeed");

        // Bottom-right margin (blank white paper).
        let idx = ((750 * light.width + 580) * 4) as usize;
        let light_bytes = light.as_bgra_bytes();
        let dark_bytes = dark.as_bgra_bytes();

        assert!(light_bytes[idx] > 240 && light_bytes[idx + 2] > 240);
        assert!(
            dark_bytes[idx] < 40 && dark_bytes[idx + 1] < 40 && dark_bytes[idx + 2] < 40,
            "Expected dark background (<40), got B={} G={} R={}",
            dark_bytes[idx],
            dark_bytes[idx + 1],
            dark_bytes[idx + 2]
        );
    }

    #[test]
    fn extracts_text_and_bounds_from_demo_pdf() {
        let pdfium = create_pdfium().expect("PDFium should load");
        let doc = PdfDoc::open(&pdfium, &demo_pdf_path()).expect("demo.pdf should open");
        let page_text = doc
            .extract_page_text(0)
            .expect("page 0 text extraction should succeed");
        let full = page_text.extract_slice(0, page_text.chars.len().saturating_sub(1));
        assert!(
            full.contains("NewPdf Prototype"),
            "Expected extracted text to contain 'NewPdf Prototype', got: {full}"
        );
        assert!(
            page_text
                .chars
                .iter()
                .any(|c| c.right > c.left && c.bottom > c.top)
        );
    }

    #[test]
    fn extracts_hierarchical_toc_from_demo_pdf() {
        let pdfium = create_pdfium().expect("PDFium should load");
        let doc = PdfDoc::open(&pdfium, &demo_pdf_path()).expect("demo.pdf should open");
        let toc = doc.toc();
        assert_eq!(toc.len(), 3);
        assert_eq!(toc[0].title, "1. NewPdf Prototype");
        assert_eq!(toc[0].depth, 0);
        assert_eq!(toc[0].page_index, Some(0));
        assert_eq!(toc[1].title, "1.1 Navigation & Zoom");
        assert_eq!(toc[1].depth, 1);
        assert_eq!(toc[1].page_index, Some(1));
        assert_eq!(toc[2].title, "2. Dark Mode & Color Check");
        assert_eq!(toc[2].depth, 0);
        assert_eq!(toc[2].page_index, Some(2));
    }

    #[test]
    fn filters_toc_entries_case_insensitively() {
        let entries = vec![
            TocEntry {
                title: "1. Introduction".to_owned(),
                depth: 0,
                page_index: Some(0),
                y_offset_pt: None,
            },
            TocEntry {
                title: "2.1 Stochastic Calculus".to_owned(),
                depth: 1,
                page_index: Some(5),
                y_offset_pt: None,
            },
        ];
        let matched = filter_toc(&entries, "calc stoch");
        assert_eq!(matched.len(), 1);
        assert_eq!(matched[0].page_index, Some(5));
    }
}
