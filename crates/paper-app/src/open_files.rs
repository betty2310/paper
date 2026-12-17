//! PDFs the system asks Paper to open: from Finder, the Dock, a file
//! association, or the command line.
//!
//! The system offers Paper for PDFs because the app says it views them: in
//! `CFBundleDocumentTypes` of `packaging/macos/Info.plist`, in the
//! `MimeType` of `packaging/linux/paper.desktop`, and on Windows in the
//! keys `register_pdf_handler` writes. Each lists Paper under "Open With"
//! without taking PDFs from the system's viewer; the user makes Paper the
//! default there.

use std::path::{Path, PathBuf};

/// Whether the file is a PDF by its name. The engine checks its bytes.
pub fn is_pdf(path: &Path) -> bool {
    path.extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("pdf"))
}

/// The PDF a `file://` URL names, such as one macOS opens the app with.
pub fn path_from_url(text: &str) -> Option<PathBuf> {
    let url = url::Url::parse(text).ok()?;
    if url.scheme() != "file" {
        return None;
    }
    url.to_file_path().ok().filter(|path| is_pdf(path))
}

/// Lists Paper under "Open with" for PDFs, for this user only. A release
/// on Windows is a folder that runs from where it was unpacked, with no
/// installer to write these keys, so the app writes them each time it
/// starts and they follow the folder if it moves.
#[cfg(windows)]
pub fn register_pdf_handler() {
    use std::os::windows::process::CommandExt as _;

    /// Runs `reg.exe` without a console window.
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const PROG_ID: &str = r"HKCU\Software\Classes\Paper.pdf";

    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let name = exe
        .file_name()
        .map_or_else(|| "paper.exe".into(), |name| name.to_string_lossy());
    let applications = format!(r"HKCU\Software\Classes\Applications\{name}\SupportedTypes");
    let exe = exe.display().to_string();
    let open = format!("\"{exe}\" \"%1\"");
    let keys: [(String, Option<&str>, String); 5] = [
        (PROG_ID.to_string(), None, "PDF Document".to_string()),
        (format!(r"{PROG_ID}\DefaultIcon"), None, format!("{exe},0")),
        (format!(r"{PROG_ID}\shell\open\command"), None, open),
        (
            r"HKCU\Software\Classes\.pdf\OpenWithProgids".to_string(),
            Some("Paper.pdf"),
            String::new(),
        ),
        (applications, Some(".pdf"), String::new()),
    ];
    for (key, name, data) in keys {
        let mut reg = std::process::Command::new("reg");
        reg.args(["add", &key, "/f"]);
        match name {
            Some(name) => reg.args(["/v", name]),
            None => reg.arg("/ve"),
        };
        reg.args(["/d", &data]).creation_flags(CREATE_NO_WINDOW);
        if let Err(error) = reg.status() {
            eprintln!("paper-app: cannot register as a PDF viewer: {error}");
            return;
        }
    }
}

// The URLs are the ones macOS sends. On Windows a file URL needs a drive
// letter to be a path.
#[cfg(all(test, unix))]
mod tests {
    use super::path_from_url;
    use std::path::PathBuf;

    #[test]
    fn file_urls_become_paths_and_only_pdfs_are_kept() {
        assert_eq!(
            path_from_url("file:///Users/me/Drafts/My%20Paper%20v2.PDF"),
            Some(PathBuf::from("/Users/me/Drafts/My Paper v2.PDF"))
        );
        assert_eq!(path_from_url("file:///Users/me/notes.txt"), None);
        assert_eq!(path_from_url("https://example.com/paper.pdf"), None);
        assert_eq!(path_from_url("not a url"), None);
    }
}
