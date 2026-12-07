use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

const MAX_HISTORY_ENTRIES: usize = 100;

/// Stored reading state for a recently opened PDF document.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct RecentDoc {
    pub path: PathBuf,
    pub file_name: String,
    pub scroll_x: f32,
    pub scroll_y: f32,
    pub zoom: f32,
    pub page_index: usize,
    pub page_count: usize,
    pub last_opened_unix: u64,
}

/// Persistent most-recently-used list of PDFs and their last reading positions.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct DocumentHistory {
    entries: Vec<RecentDoc>,
}

impl DocumentHistory {
    /// Loads history from disk, returning empty history if missing or invalid.
    pub fn load(path: &Path) -> Self {
        let Ok(raw) = fs::read_to_string(path) else {
            return Self::default();
        };
        serde_json::from_str(&raw).unwrap_or_default()
    }

    /// Saves history to disk (best-effort; ignores filesystem write errors).
    pub fn persist(&self, path: &Path) {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(json) = serde_json::to_string_pretty(self) {
            let _ = fs::write(path, json);
        }
    }

    /// Inserts or moves a document to the front of the MRU list.
    pub fn record(&mut self, mut doc: RecentDoc) {
        let canonical = canonicalize_or_keep(&doc.path);
        doc.path = canonical.clone();
        self.entries.retain(|entry| entry.path != canonical);
        self.entries.insert(0, doc);
        self.entries.truncate(MAX_HISTORY_ENTRIES);
    }

    /// Returns the saved state for the given document path, if any.
    pub fn get(&self, path: &Path) -> Option<&RecentDoc> {
        let canonical = canonicalize_or_keep(path);
        self.entries.iter().find(|entry| entry.path == canonical)
    }

    /// Returns the most recently opened document that still exists on disk.
    pub fn most_recent_existing(&self) -> Option<&RecentDoc> {
        self.entries.iter().find(|entry| entry.path.exists())
    }

    /// Returns the most recently opened document other than `current` that still exists.
    pub fn previous_existing(&self, current: Option<&Path>) -> Option<&RecentDoc> {
        let canonical_current = current.map(canonicalize_or_keep);
        self.entries.iter().find(|entry| {
            let differs = canonical_current
                .as_ref()
                .is_none_or(|cur| &entry.path != cur);
            differs && entry.path.exists()
        })
    }

    /// Returns existing entries matching all whitespace-separated query tokens (case-insensitive).
    pub fn filtered(&self, query: &str) -> Vec<&RecentDoc> {
        let tokens: Vec<String> = query
            .split_whitespace()
            .map(|t| t.to_ascii_lowercase())
            .collect();

        self.entries
            .iter()
            .filter(|entry| entry.path.exists())
            .filter(|entry| {
                if tokens.is_empty() {
                    return true;
                }
                let name = entry.file_name.to_ascii_lowercase();
                let full = entry.path.to_string_lossy().to_ascii_lowercase();
                tokens
                    .iter()
                    .all(|tok| name.contains(tok) || full.contains(tok))
            })
            .collect()
    }
}

/// Returns the history file path (`NEWPDF_HISTORY` or `~/.config/newpdf/history.json`).
pub fn default_history_path() -> PathBuf {
    if let Some(override_path) = std::env::var_os("NEWPDF_HISTORY")
        && !override_path.is_empty()
    {
        return PathBuf::from(override_path);
    }

    if let Some(home) = dirs::home_dir() {
        return home.join(".config").join("newpdf").join("history.json");
    }

    PathBuf::from("history.json")
}

/// Canonicalizes `path` when possible, keeping the original path otherwise.
pub fn canonicalize_or_keep(path: &Path) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

/// Replaces `$HOME` prefix with `~` for compact UI display.
pub fn shorten_path(path: &Path) -> String {
    if let Some(home) = dirs::home_dir()
        && let Ok(stripped) = path.strip_prefix(&home)
    {
        return format!("~/{}", stripped.display());
    }
    path.display().to_string()
}

/// Current UNIX timestamp in seconds.
pub fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Converts a `file://` URL (from macOS Finder / `on_open_urls`) or raw path into a `PathBuf`.
pub fn file_url_to_path(url: &str) -> Option<PathBuf> {
    let trimmed = url.trim();
    if trimmed.starts_with('/') {
        return Some(PathBuf::from(trimmed));
    }
    let rest = trimmed.strip_prefix("file://")?;
    let path_part = if let Some(after_host) = rest.strip_prefix("localhost/") {
        after_host
    } else {
        rest
    };
    let path_part = if path_part.starts_with('/') {
        path_part.to_owned()
    } else {
        format!("/{path_part}")
    };

    let bytes = path_part.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2]))
        {
            decoded.push((hi << 4) | lo);
            i += 3;
            continue;
        }
        decoded.push(bytes[i]);
        i += 1;
    }

    String::from_utf8(decoded).ok().map(PathBuf::from)
}

#[inline]
fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_file(name: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!(
            "newpdf_hist_{}_{}_{}.pdf",
            name,
            std::process::id(),
            now_unix_secs()
        ));
        fs::write(&path, b"%PDF-1.4").expect("create temp file");
        path
    }

    fn make_doc(path: &Path, scroll_y: f32, zoom: f32) -> RecentDoc {
        RecentDoc {
            path: path.to_path_buf(),
            file_name: path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
            scroll_x: 12.0,
            scroll_y,
            zoom,
            page_index: 4,
            page_count: 10,
            last_opened_unix: 100,
        }
    }

    #[test]
    fn records_mru_order_and_deduplicates_paths() {
        let a = temp_file("a");
        let b = temp_file("b");
        let mut hist = DocumentHistory::default();

        hist.record(make_doc(&a, 100.0, 1.2));
        hist.record(make_doc(&b, 200.0, 1.5));
        hist.record(make_doc(&a, 350.0, 1.8));

        let list = hist.filtered("");
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].path, canonicalize_or_keep(&a));
        assert_eq!(list[0].scroll_y, 350.0);
        assert_eq!(list[1].path, canonicalize_or_keep(&b));

        let _ = fs::remove_file(a);
        let _ = fs::remove_file(b);
    }

    #[test]
    fn persists_and_reloads_exact_scroll_and_zoom() {
        let pdf = temp_file("persist");
        let json_path = std::env::temp_dir().join(format!(
            "newpdf_hist_store_{}_{}.json",
            std::process::id(),
            now_unix_secs()
        ));
        let mut hist = DocumentHistory::default();
        hist.record(make_doc(&pdf, 742.5, 1.63));
        hist.persist(&json_path);

        let loaded = DocumentHistory::load(&json_path);
        let restored = loaded.get(&pdf).expect("saved entry must exist");
        assert_eq!(restored.scroll_x, 12.0);
        assert_eq!(restored.scroll_y, 742.5);
        assert_eq!(restored.zoom, 1.63);
        assert_eq!(restored.page_index, 4);

        let _ = fs::remove_file(pdf);
        let _ = fs::remove_file(json_path);
    }

    #[test]
    fn previous_existing_skips_current_document() {
        let a = temp_file("prev_a");
        let b = temp_file("prev_b");
        let mut hist = DocumentHistory::default();

        hist.record(make_doc(&b, 50.0, 1.0));
        hist.record(make_doc(&a, 90.0, 1.1));

        let prev = hist
            .previous_existing(Some(&a))
            .expect("should find b as previous");
        assert_eq!(prev.path, canonicalize_or_keep(&b));

        let _ = fs::remove_file(a);
        let _ = fs::remove_file(b);
    }

    #[test]
    fn filters_by_filename_and_path_case_insensitively() {
        let a = temp_file("nlp_guide");
        let b = temp_file("finance_notes");
        let mut hist = DocumentHistory::default();

        hist.record(make_doc(&a, 0.0, 1.0));
        hist.record(make_doc(&b, 0.0, 1.0));

        let matches = hist.filtered("NLP");
        assert_eq!(matches.len(), 1);
        assert_eq!(matches[0].path, canonicalize_or_keep(&a));

        let _ = fs::remove_file(a);
        let _ = fs::remove_file(b);
    }

    #[test]
    fn decodes_file_urls_with_spaces_and_utf8() {
        let decoded = file_url_to_path("file:///Users/oli/Guide%20d%27%C3%A9tude.pdf")
            .expect("must decode file URL");
        assert_eq!(decoded, PathBuf::from("/Users/oli/Guide d'étude.pdf"));
        assert_eq!(
            file_url_to_path("file://localhost/tmp/test.pdf"),
            Some(PathBuf::from("/tmp/test.pdf"))
        );
        assert!(file_url_to_path("https://example.com/a.pdf").is_none());
    }
}
