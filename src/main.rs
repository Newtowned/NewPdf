mod commands;
mod config;
mod history;
mod layout;
mod pdf;
mod print;
mod text;
mod viewer;

use std::path::{Path, PathBuf};

use anyhow::Result;

use crate::history::DocumentHistory;
use crate::pdf::{PdfDoc, create_pdfium};

const DEFAULT_SAMPLE_PDF: &str = "samples/demo.pdf";

enum CliCommand {
    Check(PathBuf),
    Open(Option<PathBuf>),
}

fn parse_args() -> CliCommand {
    let mut args = std::env::args().skip(1);
    match args.next().as_deref() {
        Some("--check") => {
            let path = args
                .next()
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from(DEFAULT_SAMPLE_PDF));
            CliCommand::Check(path)
        }
        Some(path) => CliCommand::Open(Some(PathBuf::from(path))),
        None => CliCommand::Open(None),
    }
}

fn run_check(path: &Path) -> Result<()> {
    let pdfium = create_pdfium()?;
    let doc = PdfDoc::open(&pdfium, path)?;
    let rendered = doc.render_page_bgra(0, 1200, None, false)?;
    println!(
        "OK: {} ({} pages, {}x{}px)",
        path.display(),
        doc.page_count(),
        rendered.width,
        rendered.height
    );
    Ok(())
}

fn main() -> Result<()> {
    match parse_args() {
        CliCommand::Check(path) => run_check(&path),
        CliCommand::Open(maybe_path) => {
            let config_path = config::default_config_path();
            let (cfg, config_notice) = config::load_or_create(&config_path);
            let history_path = history::default_history_path();
            let history = DocumentHistory::load(&history_path);
            let pdfium: &'static _ = Box::leak(Box::new(create_pdfium()?));

            let initial_path = match maybe_path {
                Some(path) => Some(path),
                None => history
                    .most_recent_existing()
                    .map(|entry| entry.path.clone())
                    .or_else(|| {
                        let demo = PathBuf::from(DEFAULT_SAMPLE_PDF);
                        demo.exists().then_some(demo)
                    }),
            };

            let (doc, doc_path, file_name) = match initial_path {
                Some(path) => {
                    let canonical = history::canonicalize_or_keep(&path);
                    let doc = PdfDoc::open(pdfium, &canonical)?;
                    let name = canonical
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_else(|| canonical.display().to_string());
                    (Some(doc), Some(canonical), Some(name))
                }
                None => (None, None, None),
            };

            viewer::run_app(viewer::ViewerLaunch {
                pdfium,
                doc,
                doc_path,
                file_name,
                config: cfg,
                config_path,
                history,
                history_path,
                initial_notice: config_notice,
            });
            Ok(())
        }
    }
}
