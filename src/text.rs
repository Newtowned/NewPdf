/// Character box in top-down PDF point coordinates (`y = 0` at top of page).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PageChar {
    pub ch: char,
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl PageChar {
    fn height(&self) -> f32 {
        (self.bottom - self.top).max(1.0)
    }

    fn is_line_break(&self) -> bool {
        matches!(self.ch, '\n' | '\r')
    }
}

/// Merged selection highlight rectangle in top-down PDF point coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HighlightRect {
    pub left: f32,
    pub top: f32,
    pub width: f32,
    pub height: f32,
}

/// Extracted character list and bounds for one PDF page.
#[derive(Clone, Debug, Default)]
pub struct PageText {
    pub chars: Vec<PageChar>,
}

impl PageText {
    /// Returns the character index nearest to `(pt_x, pt_y)` in top-down PDF points.
    pub fn nearest_char_index(&self, pt_x: f32, pt_y: f32) -> Option<usize> {
        let mut best: Option<(usize, f32)> = None;
        let mut fallback: Option<(usize, f32)> = None;

        for (idx, c) in self.chars.iter().enumerate() {
            let dx = if pt_x < c.left {
                c.left - pt_x
            } else if pt_x > c.right {
                pt_x - c.right
            } else {
                0.0
            };
            let dy = if pt_y < c.top {
                c.top - pt_y
            } else if pt_y > c.bottom {
                pt_y - c.bottom
            } else {
                0.0
            };

            let score = dy * 4.0 + dx;
            if c.is_line_break() || (c.right - c.left <= 0.01 && c.bottom - c.top <= 0.01) {
                if fallback.is_none_or(|(_, best_s)| score < best_s) {
                    fallback = Some((idx, score));
                }
                continue;
            }

            if best.is_none_or(|(_, best_s)| score < best_s) {
                best = Some((idx, score));
            }
        }

        best.or(fallback).map(|(idx, _)| idx)
    }

    /// Expands `index` to the surrounding non-whitespace word range `(start, end)` inclusive.
    pub fn word_bounds(&self, index: usize) -> (usize, usize) {
        if self.chars.is_empty() {
            return (0, 0);
        }
        let idx = index.min(self.chars.len() - 1);
        if self.chars[idx].ch.is_whitespace() {
            return (idx, idx);
        }

        let mut start = idx;
        while start > 0 && !self.chars[start - 1].ch.is_whitespace() {
            start -= 1;
        }

        let mut end = idx;
        while end + 1 < self.chars.len() && !self.chars[end + 1].ch.is_whitespace() {
            end += 1;
        }
        (start, end)
    }

    /// Expands `index` to the surrounding visual line `(start, end)` inclusive.
    pub fn line_bounds(&self, index: usize) -> (usize, usize) {
        if self.chars.is_empty() {
            return (0, 0);
        }
        let idx = index.min(self.chars.len() - 1);
        let anchor = self.chars[idx];
        let tol = anchor.height() * 0.65;

        let mut start = idx;
        while start > 0 {
            let prev = self.chars[start - 1];
            if prev.is_line_break() {
                break;
            }
            if !prev.ch.is_whitespace() && (prev.top - anchor.top).abs() > tol {
                break;
            }
            start -= 1;
        }

        let mut end = idx;
        while end + 1 < self.chars.len() {
            let next = self.chars[end + 1];
            if next.is_line_break() {
                break;
            }
            if !next.ch.is_whitespace() && (next.top - anchor.top).abs() > tol {
                break;
            }
            end += 1;
        }
        (start, end)
    }

    /// Merges adjacent selected characters on the same visual line into highlight rectangles.
    pub fn highlight_rects(&self, start: usize, end: usize) -> Vec<HighlightRect> {
        if self.chars.is_empty() || start > end || start >= self.chars.len() {
            return Vec::new();
        }
        let end = end.min(self.chars.len() - 1);
        let mut rects: Vec<HighlightRect> = Vec::new();

        for c in &self.chars[start..=end] {
            if c.is_line_break() {
                continue;
            }
            let width = (c.right - c.left).max(2.0);
            let height = c.height();

            if let Some(last) = rects.last_mut() {
                let same_line = (last.top - c.top).abs() <= last.height.max(height) * 0.6;
                let close_horizontally = c.left <= last.left + last.width + height * 1.5
                    && c.right >= last.left - height * 0.5;
                if same_line && close_horizontally {
                    let new_left = last.left.min(c.left);
                    let new_right = (last.left + last.width).max(c.left + width);
                    let new_top = last.top.min(c.top);
                    let new_bottom = (last.top + last.height).max(c.top + height);
                    last.left = new_left;
                    last.top = new_top;
                    last.width = new_right - new_left;
                    last.height = new_bottom - new_top;
                    continue;
                }
            }

            rects.push(HighlightRect {
                left: c.left,
                top: c.top,
                width,
                height,
            });
        }

        rects
    }

    /// Extracts selected text from `start..=end`, normalizing line endings cleanly.
    pub fn extract_slice(&self, start: usize, end: usize) -> String {
        if self.chars.is_empty() || start > end || start >= self.chars.len() {
            return String::new();
        }
        let end = end.min(self.chars.len() - 1);
        let mut out = String::with_capacity(end - start + 1);
        let mut prev_visual: Option<PageChar> = None;
        let mut just_wrote_newline = false;

        for &c in &self.chars[start..=end] {
            if c.ch == '\r' {
                continue;
            }
            if c.ch == '\n' {
                if !just_wrote_newline {
                    out.push('\n');
                    just_wrote_newline = true;
                }
                continue;
            }

            if !c.ch.is_whitespace()
                && let Some(prev) = prev_visual
                && !just_wrote_newline
                && c.top - prev.top > prev.height().max(c.height()) * 0.75
            {
                out.push('\n');
            }

            out.push(c.ch);
            just_wrote_newline = false;
            if !c.ch.is_whitespace() {
                prev_visual = Some(c);
            }
        }

        out
    }
}

/// Position of a character within the document.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct TextPos {
    pub page: usize,
    pub char_index: usize,
}

/// Active text selection spanning one or more pages.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextSelection {
    pub anchor: TextPos,
    pub focus: TextPos,
}

impl TextSelection {
    /// Returns `(start, end)` ordered from earlier to later document position.
    pub fn ordered(&self) -> (TextPos, TextPos) {
        if self.anchor <= self.focus {
            (self.anchor, self.focus)
        } else {
            (self.focus, self.anchor)
        }
    }

    /// Returns the inclusive character range `(start, end)` selected on `page`, if any.
    pub fn page_range(&self, page: usize, char_count: usize) -> Option<(usize, usize)> {
        if char_count == 0 {
            return None;
        }
        let (start, end) = self.ordered();
        if page < start.page || page > end.page {
            return None;
        }
        let lo = if page == start.page {
            start.char_index.min(char_count - 1)
        } else {
            0
        };
        let hi = if page == end.page {
            end.char_index.min(char_count - 1)
        } else {
            char_count - 1
        };
        (lo <= hi).then_some((lo, hi))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_line(text: &str, start_x: f32, top: f32) -> Vec<PageChar> {
        text.chars()
            .enumerate()
            .map(|(i, ch)| {
                let left = start_x + (i as f32) * 8.0;
                PageChar {
                    ch,
                    left,
                    top,
                    right: left + 7.5,
                    bottom: top + 12.0,
                }
            })
            .collect()
    }

    #[test]
    fn nearest_char_index_hits_expected_character() {
        let page = PageText {
            chars: make_line("Hello world", 50.0, 100.0),
        };
        // 'w' is at index 6 -> x = 50 + 48 = 98..105.5
        assert_eq!(page.nearest_char_index(101.0, 106.0), Some(6));
    }

    #[test]
    fn word_and_line_bounds_expand_cleanly() {
        let mut chars = make_line("First line", 50.0, 100.0);
        chars.push(PageChar {
            ch: '\n',
            left: 130.0,
            top: 100.0,
            right: 130.0,
            bottom: 112.0,
        });
        let line1_end = chars.len() - 2;
        chars.extend(make_line("Second line", 50.0, 122.0));

        let page = PageText { chars };
        assert_eq!(page.word_bounds(7), (6, 9));
        assert_eq!(page.line_bounds(7), (0, line1_end));
    }

    #[test]
    fn merges_same_line_chars_into_single_highlight_rect() {
        let mut chars = make_line("Hello", 50.0, 100.0);
        chars.extend(make_line("World", 50.0, 122.0));
        let page = PageText { chars };

        let rects = page.highlight_rects(0, 9);
        assert_eq!(rects.len(), 2);
        assert_eq!(rects[0].left, 50.0);
        assert_eq!(rects[0].top, 100.0);
        assert_eq!(rects[1].top, 122.0);
    }

    #[test]
    fn extracts_selected_text_across_lines() {
        let mut chars = make_line("Alpha", 50.0, 100.0);
        chars.extend(make_line("Beta", 50.0, 124.0));
        let page = PageText { chars };

        let sel = TextSelection {
            anchor: TextPos {
                page: 0,
                char_index: 0,
            },
            focus: TextPos {
                page: 0,
                char_index: 8,
            },
        };
        let (lo, hi) = sel.page_range(0, page.chars.len()).expect("range");
        assert_eq!(page.extract_slice(lo, hi), "Alpha\nBeta");
    }
}
