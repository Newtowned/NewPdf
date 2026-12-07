use std::ops::Range;

use crate::pdf::PageDimensions;

/// Positioned rectangle for a single page inside the continuous vertical stream.
#[derive(Clone, Copy, Debug)]
pub struct PageSlot {
    pub index: usize,
    pub top: f32,
    pub bottom: f32,
    pub width: f32,
    pub height: f32,
}

/// Cumulative vertical layout for all pages in a document at a given zoom level.
pub struct DocumentLayout {
    pub slots: Vec<PageSlot>,
    pub total_height: f32,
    pub max_page_width: f32,
    padding_px: f32,
}

impl DocumentLayout {
    /// Computes vertical page positions separated by `page_gap_px`.
    pub fn new(pages: &[PageDimensions], zoom: f32, page_gap_px: f32, padding_px: f32) -> Self {
        let mut slots = Vec::with_capacity(pages.len());
        let mut cursor_y = padding_px;
        let mut max_page_width: f32 = 0.0;

        for (index, dims) in pages.iter().enumerate() {
            let width = dims.width_pt * zoom;
            let height = dims.height_pt * zoom;
            let top = cursor_y;
            let bottom = top + height;
            max_page_width = max_page_width.max(width);
            slots.push(PageSlot {
                index,
                top,
                bottom,
                width,
                height,
            });
            cursor_y = bottom + page_gap_px;
        }

        let total_height = slots
            .last()
            .map(|last| last.bottom + padding_px)
            .unwrap_or(0.0);

        Self {
            slots,
            total_height,
            max_page_width,
            padding_px,
        }
    }

    /// Returns the contiguous range of pages intersecting `[scroll_y - overscan, scroll_y + viewport_h + overscan]`.
    pub fn visible_pages(
        &self,
        scroll_y: f32,
        viewport_h: f32,
        overscan_px: f32,
    ) -> Range<usize> {
        if self.slots.is_empty() {
            return 0..0;
        }
        let min_y = (scroll_y - overscan_px).max(0.0);
        let max_y = scroll_y + viewport_h + overscan_px;

        let start = self.slots.partition_point(|slot| slot.bottom < min_y);
        let end = self.slots.partition_point(|slot| slot.top <= max_y);
        start..end.max(start)
    }

    /// Returns the page index under the reading anchor (35% down the viewport).
    pub fn current_page_at(&self, scroll_y: f32, viewport_h: f32) -> usize {
        if self.slots.is_empty() {
            return 0;
        }
        let anchor = (scroll_y + viewport_h * 0.35).max(0.0);
        let idx = self.slots.partition_point(|slot| slot.bottom < anchor);
        idx.min(self.slots.len() - 1)
    }

    /// Returns the scroll offset that aligns the top of `page_index` with the viewport padding.
    pub fn page_scroll_top(&self, page_index: usize) -> f32 {
        self.slots
            .get(page_index)
            .map(|slot| (slot.top - self.padding_px).max(0.0))
            .unwrap_or(0.0)
    }
}

/// Computes the zoom factor needed to fit `page_width_pt` inside `viewport_w` minus horizontal padding.
pub fn fit_width_zoom(viewport_w: f32, page_width_pt: f32, padding_px: f32) -> f32 {
    let available_w = (viewport_w - padding_px * 2.0).max(100.0);
    available_w / page_width_pt.max(1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_pages(count: usize) -> Vec<PageDimensions> {
        vec![
            PageDimensions {
                width_pt: 600.0,
                height_pt: 800.0,
            };
            count
        ]
    }

    #[test]
    fn computes_continuous_offsets_and_total_height() {
        let layout = DocumentLayout::new(&sample_pages(3), 1.0, 20.0, 24.0);
        assert_eq!(layout.slots.len(), 3);
        assert_eq!(layout.slots[0].top, 24.0);
        assert_eq!(layout.slots[0].bottom, 824.0);
        assert_eq!(layout.slots[1].top, 844.0);
        assert_eq!(layout.slots[1].bottom, 1644.0);
        assert_eq!(layout.slots[2].top, 1664.0);
        assert_eq!(layout.slots[2].bottom, 2464.0);
        assert_eq!(layout.total_height, 2488.0);
        assert_eq!(layout.page_scroll_top(1), 820.0);
    }

    #[test]
    fn visible_pages_spans_page_boundaries_and_culls_offscreen() {
        let layout = DocumentLayout::new(&sample_pages(5), 1.0, 20.0, 24.0);
        assert_eq!(layout.visible_pages(0.0, 500.0, 0.0), 0..1);
        assert_eq!(layout.visible_pages(700.0, 400.0, 0.0), 0..2);
        assert_eq!(layout.visible_pages(1700.0, 500.0, 0.0), 2..3);
    }

    #[test]
    fn current_page_tracks_continuous_scroll() {
        let layout = DocumentLayout::new(&sample_pages(4), 1.0, 20.0, 24.0);
        assert_eq!(layout.current_page_at(0.0, 800.0), 0);
        assert_eq!(layout.current_page_at(700.0, 800.0), 1);
        assert_eq!(layout.current_page_at(1600.0, 800.0), 2);
        assert_eq!(layout.current_page_at(5000.0, 800.0), 3);
    }

    #[test]
    fn computes_fit_width_zoom() {
        let zoom = fit_width_zoom(1248.0, 600.0, 24.0);
        assert!((zoom - 2.0).abs() < 1e-4);
    }
}
