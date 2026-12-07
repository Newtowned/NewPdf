/// Unique identifier for every user-executable command in NewPdf.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CommandId {
    OpenFile,
    RecentDocuments,
    PreviousDocument,
    FitToWidth,
    ZoomIn,
    ZoomOut,
    ResetZoom,
    ToggleDarkMode,
    NextPage,
    PreviousPage,
    FirstPage,
    LastPage,
    TableOfContents,
    ScrollDown,
    ScrollUp,
    HalfPageDown,
    HalfPageUp,
    CopySelection,
    ClearSelection,
    PrintDocument,
    OpenConfigEditor,
    ReloadConfig,
    ShowKeybindings,
    Quit,
}

/// Metadata for a command displayed in the `:` palette and `?` shortcuts help.
#[derive(Clone, Copy, Debug)]
pub struct CommandSpec {
    pub id: CommandId,
    pub title: &'static str,
    pub category: &'static str,
    pub shortcut: &'static str,
    pub keywords: &'static str,
}

/// Master list of all commands in NewPdf.
pub const COMMANDS: &[CommandSpec] = &[
    CommandSpec {
        id: CommandId::OpenFile,
        title: "Open PDF...",
        category: "Documents",
        shortcut: "Shift+O",
        keywords: "browse file picker dialog load Cmd+O",
    },
    CommandSpec {
        id: CommandId::RecentDocuments,
        title: "Recent Documents",
        category: "Documents",
        shortcut: "o",
        keywords: "history list switch jump",
    },
    CommandSpec {
        id: CommandId::PreviousDocument,
        title: "Switch to Previous Document",
        category: "Documents",
        shortcut: "Tab",
        keywords: "toggle back recent alternate",
    },
    CommandSpec {
        id: CommandId::PrintDocument,
        title: "Print Document...",
        category: "Documents",
        shortcut: "Cmd+P",
        keywords: "printer pdfkit paper export",
    },
    CommandSpec {
        id: CommandId::FitToWidth,
        title: "Fit Page to Width",
        category: "View",
        shortcut: "=",
        keywords: "zoom full width fill screen",
    },
    CommandSpec {
        id: CommandId::ZoomIn,
        title: "Zoom In",
        category: "View",
        shortcut: "+ / Cmd+=",
        keywords: "magnify larger scale",
    },
    CommandSpec {
        id: CommandId::ZoomOut,
        title: "Zoom Out",
        category: "View",
        shortcut: "- / Cmd+-",
        keywords: "shrink smaller scale",
    },
    CommandSpec {
        id: CommandId::ResetZoom,
        title: "Reset Zoom",
        category: "View",
        shortcut: "0 / Cmd+0",
        keywords: "default 100%",
    },
    CommandSpec {
        id: CommandId::ToggleDarkMode,
        title: "Toggle Dark Mode",
        category: "View",
        shortcut: "i",
        keywords: "theme invert night reading light",
    },
    CommandSpec {
        id: CommandId::ScrollDown,
        title: "Scroll Down",
        category: "Navigation",
        shortcut: "j / Down",
        keywords: "move step forward",
    },
    CommandSpec {
        id: CommandId::ScrollUp,
        title: "Scroll Up",
        category: "Navigation",
        shortcut: "k / Up",
        keywords: "move step backward",
    },
    CommandSpec {
        id: CommandId::HalfPageDown,
        title: "Scroll Half Page Down",
        category: "Navigation",
        shortcut: "d / Space",
        keywords: "pagedown jump",
    },
    CommandSpec {
        id: CommandId::HalfPageUp,
        title: "Scroll Half Page Up",
        category: "Navigation",
        shortcut: "u / PageUp",
        keywords: "shift+space jump",
    },
    CommandSpec {
        id: CommandId::NextPage,
        title: "Next Page",
        category: "Navigation",
        shortcut: "n / Right",
        keywords: "jump page forward",
    },
    CommandSpec {
        id: CommandId::PreviousPage,
        title: "Previous Page",
        category: "Navigation",
        shortcut: "p / Left",
        keywords: "jump page backward",
    },
    CommandSpec {
        id: CommandId::FirstPage,
        title: "Go to First Page",
        category: "Navigation",
        shortcut: "g / Home",
        keywords: "top beginning start",
    },
    CommandSpec {
        id: CommandId::LastPage,
        title: "Go to Last Page",
        category: "Navigation",
        shortcut: "G / End",
        keywords: "bottom end",
    },
    CommandSpec {
        id: CommandId::TableOfContents,
        title: "Table of Contents",
        category: "Navigation",
        shortcut: "t",
        keywords: "toc outline chapters sections headings",
    },
    CommandSpec {
        id: CommandId::CopySelection,
        title: "Copy Selected Text",
        category: "Selection",
        shortcut: "Cmd+C / y",
        keywords: "clipboard yank text",
    },
    CommandSpec {
        id: CommandId::ClearSelection,
        title: "Clear Text Selection",
        category: "Selection",
        shortcut: "Esc",
        keywords: "deselect cancel highlight",
    },
    CommandSpec {
        id: CommandId::OpenConfigEditor,
        title: "Open Config in Editor",
        category: "App",
        shortcut: "Cmd+R",
        keywords: "settings preferences toml edit",
    },
    CommandSpec {
        id: CommandId::ReloadConfig,
        title: "Reload Config",
        category: "App",
        shortcut: "r",
        keywords: "refresh settings preferences toml",
    },
    CommandSpec {
        id: CommandId::ShowKeybindings,
        title: "Show Keyboard Shortcuts",
        category: "App",
        shortcut: "?",
        keywords: "help keys bindings reference",
    },
    CommandSpec {
        id: CommandId::Quit,
        title: "Quit NewPdf",
        category: "App",
        shortcut: "q / Cmd+Q",
        keywords: "exit close app",
    },
];

/// Filters commands by whitespace-separated case-insensitive tokens across title, category, shortcut, and keywords.
pub fn filter_commands(query: &str) -> Vec<&'static CommandSpec> {
    let tokens: Vec<String> = query
        .split_whitespace()
        .map(|t| t.to_ascii_lowercase())
        .collect();

    COMMANDS
        .iter()
        .filter(|cmd| {
            if tokens.is_empty() {
                return true;
            }
            let title = cmd.title.to_ascii_lowercase();
            let category = cmd.category.to_ascii_lowercase();
            let shortcut = cmd.shortcut.to_ascii_lowercase();
            let keywords = cmd.keywords.to_ascii_lowercase();

            tokens.iter().all(|tok| {
                title.contains(tok)
                    || category.contains(tok)
                    || shortcut.contains(tok)
                    || keywords.contains(tok)
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn all_commands_have_unique_ids_and_nonempty_metadata() {
        let mut seen = HashSet::new();
        for cmd in COMMANDS {
            assert!(seen.insert(cmd.id), "Duplicate CommandId: {:?}", cmd.id);
            assert!(!cmd.title.trim().is_empty());
            assert!(!cmd.category.trim().is_empty());
            assert!(!cmd.shortcut.trim().is_empty());
        }
    }

    #[test]
    fn filters_commands_by_title_shortcut_and_keywords() {
        let by_title = filter_commands("print");
        assert_eq!(by_title.len(), 1);
        assert_eq!(by_title[0].id, CommandId::PrintDocument);

        let by_shortcut = filter_commands("Cmd+R");
        assert_eq!(by_shortcut.len(), 1);
        assert_eq!(by_shortcut[0].id, CommandId::OpenConfigEditor);

        let by_keyword = filter_commands("theme night");
        assert_eq!(by_keyword.len(), 1);
        assert_eq!(by_keyword[0].id, CommandId::ToggleDarkMode);
    }

    #[test]
    fn empty_query_returns_all_commands() {
        assert_eq!(filter_commands("").len(), COMMANDS.len());
        assert_eq!(filter_commands("   ").len(), COMMANDS.len());
    }
}
