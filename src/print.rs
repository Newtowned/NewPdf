use std::path::Path;

use anyhow::{Result, bail};

#[cfg(target_os = "macos")]
mod macos {
    use std::ffi::CString;
    use std::os::raw::{c_char, c_int};
    use std::path::Path;

    use anyhow::{Context, Result, bail};

    unsafe extern "C" {
        fn newpdf_print_pdf(utf8_path: *const c_char) -> c_int;
        fn newpdf_set_app_icon_png(bytes: *const u8, len: usize);
        #[cfg(test)]
        fn newpdf_can_print_pdf(utf8_path: *const c_char) -> c_int;
    }

    fn path_to_cstring(path: &Path) -> Result<CString> {
        let s = path
            .to_str()
            .with_context(|| format!("Path is not valid UTF-8: {}", path.display()))?;
        CString::new(s).context("Path contains an unexpected NUL byte")
    }

    pub fn print_pdf(path: &Path) -> Result<()> {
        let c_path = path_to_cstring(path)?;
        // SAFETY: `c_path` is a valid NUL-terminated UTF-8 string living for the duration of the FFI call.
        let rc = unsafe { newpdf_print_pdf(c_path.as_ptr()) };
        if rc != 0 {
            bail!("PDFKit could not open document for printing (code {rc})");
        }
        Ok(())
    }

    #[cfg(test)]
    pub fn can_print_pdf(path: &Path) -> Result<()> {
        let c_path = path_to_cstring(path)?;
        // SAFETY: `c_path` is a valid NUL-terminated UTF-8 string living for the duration of the FFI call.
        let rc = unsafe { newpdf_can_print_pdf(c_path.as_ptr()) };
        if rc != 0 {
            bail!("PDFKit could not load document (code {rc})");
        }
        Ok(())
    }

    pub fn set_app_icon_png(png_bytes: &[u8]) {
        if png_bytes.is_empty() {
            return;
        }
        // SAFETY: `png_bytes` points to valid initialized memory for `png_bytes.len()` bytes.
        unsafe { newpdf_set_app_icon_png(png_bytes.as_ptr(), png_bytes.len()) };
    }
}

/// Applies the PNG bytes as the macOS Dock / application switcher icon.
pub fn set_app_icon_png(png_bytes: &[u8]) {
    #[cfg(target_os = "macos")]
    macos::set_app_icon_png(png_bytes);

    #[cfg(not(target_os = "macos"))]
    let _ = png_bytes;
}

/// Opens the native macOS print dialog for the given PDF file.
pub fn print_pdf(path: &Path) -> Result<()> {
    if !path.is_file() {
        bail!("File not found: {}", path.display());
    }

    #[cfg(target_os = "macos")]
    {
        macos::print_pdf(path)
    }

    #[cfg(not(target_os = "macos"))]
    {
        let _ = path;
        bail!("Printing is currently only supported on macOS")
    }
}

#[cfg(test)]
fn can_print_pdf(path: &Path) -> Result<()> {
    if !path.is_file() {
        bail!("File not found: {}", path.display());
    }

    #[cfg(target_os = "macos")]
    {
        macos::can_print_pdf(path)
    }

    #[cfg(not(target_os = "macos"))]
    {
        let _ = path;
        bail!("Printing is currently only supported on macOS")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn validates_demo_pdf_for_printing() {
        let demo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("samples/demo.pdf");
        can_print_pdf(&demo).expect("PDFKit should load demo.pdf for printing");
    }

    #[test]
    fn rejects_missing_pdf_path() {
        let missing = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("samples/does_not_exist.pdf");
        assert!(print_pdf(&missing).is_err());
    }
}
