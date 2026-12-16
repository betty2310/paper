//! Downloads the package of this system, checks its SHA-256, and puts the
//! new version where the running one is. The running app keeps its old
//! files open, so it goes on until the user restarts it. Each system takes
//! the package that `.github/workflows/gpui-app.yml` packs:
//!
//! - macOS takes the Sparkle zip: the signed `Paper.app` that the Swift
//!   app's Sparkle also installs. `ditto` unpacks it next to the running app
//!   and keeps its signature, `codesign` checks that the signature is whole,
//!   and two renames swap the bundles. `paper-mcp` and PDFium are in the
//!   bundle, so they change with it.
//! - Windows takes the `.zip` and Linux the `.tar.gz`. Each file of the
//!   package goes to the same place in the install folder: the folder of
//!   `paper.exe` on Windows, and the folder above `bin/` on Linux, such as
//!   `~/.local`. `self-replace` swaps the running exe. Windows does not let
//!   a running exe be overwritten, but it lets one be renamed, and
//!   `self-replace` does that. The other files, such as PDFium, are copied
//!   next to the old ones under a hidden name and then renamed over them.

use std::fs::{self, File};
use std::io::{self, Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use async_channel::Sender;
use sha2::{Digest as _, Sha256};

use super::Package;

/// How far an install is, for the tab bar.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Step {
    Downloading { received: u64, total: Option<u64> },
    Installing,
}

/// The new version is in place. The restart opens it from here.
#[derive(Clone, Debug, PartialEq)]
pub struct Installed {
    /// The app folder on macOS, the exe on Windows and Linux.
    path: PathBuf,
}

/// The tab bar shows the progress this often at most.
const PROGRESS_INTERVAL: Duration = Duration::from_millis(100);

/// The exe in the package folder.
#[cfg(windows)]
const EXE: &str = "paper.exe";
#[cfg(target_os = "linux")]
const EXE: &str = "bin/paper";

/// Blocks until the new version is in place or the install fails. The
/// error is a sentence for the user.
pub fn install(package: &Package, progress: &Sender<Step>) -> Result<Installed, String> {
    // Find out first whether this copy can change itself, so that the user
    // does not wait for a download that cannot be installed.
    let target = target()?;
    // A new folder with a random name that only this user can open, so that
    // no other user can change the package after its check. It goes away
    // when this function returns.
    let dir = tempfile::Builder::new()
        .prefix("paper-update-")
        .tempdir()
        .map_err(|err| format!("Could not make a temporary folder: {err}."))?;
    let file = download(package, dir.path(), progress)?;
    let _ = progress.force_send(Step::Installing);
    put_in_place(&file, dir.path(), &target)?;
    Ok(Installed { path: target })
}

/// Downloads the package into `dir` and checks its SHA-256 on the way.
fn download(package: &Package, dir: &Path, progress: &Sender<Step>) -> Result<PathBuf, String> {
    let failed = |err: &dyn std::fmt::Display| format!("Could not download the update: {err}.");
    // No limit for the whole body: a slow link takes long. A link that
    // stops sending fails after a minute.
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(30)))
        .timeout_recv_response(Some(Duration::from_secs(60)))
        .timeout_per_read(Some(Duration::from_secs(60)))
        .tls_config(super::tls())
        .build()
        .into();
    let mut response = agent.get(&package.url).call().map_err(|err| failed(&err))?;
    let total = response.body().content_length();
    let mut body = response.body_mut().as_reader();

    let name = package.url.rsplit('/').next().unwrap_or("package");
    let path = dir.join(name);
    let mut file = File::create(&path).map_err(|err| failed(&err))?;
    let mut hash = Sha256::new();
    let mut buffer = vec![0; 64 * 1024];
    let (mut received, mut shown) = (0, Instant::now());
    let _ = progress.force_send(Step::Downloading { received, total });
    loop {
        let read = body.read(&mut buffer).map_err(|err| failed(&err))?;
        if read == 0 {
            break;
        }
        hash.update(&buffer[..read]);
        file.write_all(&buffer[..read])
            .map_err(|err| failed(&err))?;
        received += read as u64;
        if shown.elapsed() >= PROGRESS_INTERVAL {
            shown = Instant::now();
            let _ = progress.force_send(Step::Downloading { received, total });
        }
    }
    file.flush().map_err(|err| failed(&err))?;

    if !hex(&hash.finalize()).eq_ignore_ascii_case(package.sha256.trim()) {
        return Err(
            "The download does not match the SHA-256 checksum of the release, so Paper did \
             not install it."
                .into(),
        );
    }
    Ok(path)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Starts the new version once this process has ended, so that the two
/// versions never run at the same time: the old one saves the reading
/// position as it quits and holds the library until it ends. The caller
/// then quits the app.
pub fn relaunch(installed: &Installed) -> Result<(), String> {
    #[cfg(unix)]
    let mut command = {
        let start = if cfg!(target_os = "macos") {
            r#"exec open "$app" --args "$@""#
        } else {
            r#"exec "$app" "$@""#
        };
        let mut command = Command::new("/bin/sh");
        command
            .arg("-c")
            .arg(format!(
                r#"pid=$1 app=$2; shift 2; while kill -0 "$pid" 2>/dev/null; do sleep 0.1; done; {start}"#
            ))
            .arg("sh")
            .arg(std::process::id().to_string())
            .arg(&installed.path)
            .args(std::env::args_os().skip(1));
        command
    };
    // Windows has no shell to wait in, so a hidden PowerShell waits. The new
    // version gets no arguments; it opens the most recent library, which is
    // the one open now. The paths go in the environment, so that no quoting
    // can break them.
    #[cfg(windows)]
    let mut command = {
        use std::os::windows::process::CommandExt as _;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let mut command = Command::new("powershell.exe");
        command
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                "Wait-Process -Id $env:PAPER_UPDATE_OLD_PID -ErrorAction SilentlyContinue; \
                 Start-Process -FilePath $env:PAPER_UPDATE_NEW_EXE",
            ])
            .env("PAPER_UPDATE_OLD_PID", std::process::id().to_string())
            .env("PAPER_UPDATE_NEW_EXE", &installed.path)
            .creation_flags(CREATE_NO_WINDOW);
        command
    };
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(drop)
        .map_err(|err| format!("Could not start the new version: {err}. Open Paper again."))
}

/// Fails when this folder does not let the app change it.
fn check_writable(dir: &Path) -> Result<(), String> {
    let probe = dir.join(".paper-update-check");
    match File::create_new(&probe) {
        Ok(_) => {
            let _ = fs::remove_file(&probe);
            Ok(())
        }
        Err(err) if err.kind() == io::ErrorKind::ReadOnlyFilesystem => Err(format!(
            "Paper runs from a read-only disk ({}), such as its disk image. Move it to \
             Applications or another folder of yours, open it from there, and try again.",
            dir.display()
        )),
        Err(err) => Err(format!(
            "Paper cannot change {}: {err}. Download the update from the release page.",
            dir.display()
        )),
    }
}

/// The app folder `Paper.app` that holds the running exe.
#[cfg(target_os = "macos")]
fn target() -> Result<PathBuf, String> {
    // The path can be a symbolic link. The swap must change the real app.
    let exe = std::env::current_exe()
        .and_then(fs::canonicalize)
        .map_err(|err| format!("Could not find the running app: {err}."))?;
    let app = exe
        .ancestors()
        .nth(3)
        .filter(|app| app.extension().is_some_and(|ext| ext == "app"))
        .ok_or("This copy of Paper is not in an app folder, so it cannot update itself.")?;
    // macOS runs an app that was never moved from the folder of its
    // download from a random read-only copy ("App Translocation").
    if app.to_string_lossy().contains("/AppTranslocation/") {
        return Err(
            "macOS runs this copy of Paper from a temporary place. Drag Paper \
                    to Applications, open it from there, and try again."
                .into(),
        );
    }
    check_writable(app.parent().unwrap_or(Path::new("/")))?;
    Ok(app.to_path_buf())
}

/// The running exe. Linux reads the path from `/proc/self/exe`, which names
/// the old file once the new one replaces it, so take it now.
#[cfg(not(target_os = "macos"))]
fn target() -> Result<PathBuf, String> {
    let exe =
        std::env::current_exe().map_err(|err| format!("Could not find the running app: {err}."))?;
    let root = install_root(&exe)
        .ok_or("This copy of Paper is not from a release package, so it cannot update itself.")?;
    check_writable(&root)?;
    check_writable(exe.parent().unwrap_or(&root))?;
    Ok(exe)
}

/// The folder that the package folder goes to: the folder of `paper.exe`.
#[cfg(windows)]
fn install_root(exe: &Path) -> Option<PathBuf> {
    let name = exe.file_name()?.to_str()?;
    name.eq_ignore_ascii_case(EXE)
        .then(|| exe.parent().map(Path::to_path_buf))?
}

/// The folder that the package folder goes to: the one above `bin/paper`.
#[cfg(target_os = "linux")]
fn install_root(exe: &Path) -> Option<PathBuf> {
    let bin = exe.parent()?;
    (exe.file_name()? == "paper" && bin.file_name()? == "bin")
        .then(|| bin.parent().map(Path::to_path_buf))?
}

/// Unpacks the app out of the zip into a hidden folder next to the running
/// app, then swaps the two. The swap is two renames in one folder, so a
/// failure leaves the old app where it was.
#[cfg(target_os = "macos")]
fn put_in_place(zip: &Path, _: &Path, app: &Path) -> Result<(), String> {
    let failed = |err: &dyn std::fmt::Display| format!("Could not install the update: {err}.");
    let parent = app.parent().ok_or("The app folder has no parent.")?;
    // Names of this process only, so that an old folder that could not be
    // removed, or a second copy of the app, does not block the swap.
    let pid = std::process::id();
    let staging = parent.join(format!(".paper-update-{pid}"));
    let old = parent.join(format!(".paper-old-{pid}.app"));
    let _ = fs::remove_dir_all(&staging);
    // ditto keeps the code signature, the extended attributes, and the file
    // modes of the bundle, as Sparkle's own unpack does. The zip holds
    // Paper.app at its top.
    let new = staging.join("Paper.app");
    let result = run(Command::new("ditto")
        .args(["-x", "-k"])
        .arg(zip)
        .arg(&staging))
    .map_err(|err| failed(&err))
    .and_then(|()| {
        run(Command::new("codesign")
            .args(["--verify", "--deep", "--strict"])
            .arg(&new))
        .map_err(|err| {
            format!(
                "The code signature of the new version is not whole, so Paper did not \
                     install it: {err}."
            )
        })
    })
    .and_then(|()| swap(&new, app, &old));
    let _ = fs::remove_dir_all(&staging);
    result
}

#[cfg(target_os = "macos")]
fn swap(new: &Path, app: &Path, old: &Path) -> Result<(), String> {
    let failed = |err: &dyn std::fmt::Display| format!("Could not install the update: {err}.");
    let _ = fs::remove_dir_all(old);
    if let Err(err) = fs::rename(app, old) {
        // App Management (macOS 13 and later) can stop an app with no
        // Developer ID from changing an app folder, its own included.
        return Err(if err.kind() == io::ErrorKind::PermissionDenied {
            "macOS did not let Paper replace itself. Turn on Paper in System Settings > \
             Privacy & Security > App Management, then try again."
                .into()
        } else {
            failed(&err)
        });
    }
    if let Err(err) = fs::rename(new, app) {
        let _ = fs::rename(old, app);
        return Err(failed(&err));
    }
    // The running app and a running paper-mcp keep the files that they have
    // open.
    let _ = fs::remove_dir_all(old);
    Ok(())
}

#[cfg(target_os = "macos")]
fn run(command: &mut Command) -> Result<(), String> {
    let output = command.output().map_err(|err| err.to_string())?;
    if output.status.success() {
        return Ok(());
    }
    let program = command.get_program().to_string_lossy().into_owned();
    let stderr = String::from_utf8_lossy(&output.stderr);
    Err(format!("{program} failed: {}", stderr.trim()))
}

/// Puts each file of the package in its place under the install folder.
/// Every file but the exe is first copied next to the one it replaces, so a
/// failure there changes nothing. Then the exe and the others are swapped.
#[cfg(not(target_os = "macos"))]
fn put_in_place(package: &Path, dir: &Path, exe: &Path) -> Result<(), String> {
    let failed = |err: &dyn std::fmt::Display| format!("Could not install the update: {err}.");
    let root = install_root(exe).ok_or("The running app is not in a release package.")?;
    let unpacked = dir.join("unpacked");
    let top = unpack(package, &unpacked)
        .and_then(|()| only_folder(&unpacked))
        .map_err(|err| format!("Could not unpack the update: {err}."))?;
    let new_exe = top.join(EXE);
    if !new_exe.is_file() {
        return Err(format!(
            "The update has no {EXE}, so Paper did not install it."
        ));
    }
    let mut files = Vec::new();
    list_files(&top, &top, &mut files).map_err(|err| failed(&err))?;

    let mut staged = Vec::new();
    for file in files.iter().filter(|file| **file != Path::new(EXE)) {
        match stage(&top.join(file), &root.join(file)) {
            Ok(file) => staged.push(file),
            Err(err) => {
                unstage(&staged);
                return Err(failed(&err));
            }
        }
    }
    if let Err(err) = self_replace::self_replace(&new_exe) {
        unstage(&staged);
        // On Windows, self-replace moves the running exe away before it
        // copies the new one. When the copy fails, put the checked new exe
        // there, so that the app still opens.
        if !exe.exists() {
            let _ = fs::copy(&new_exe, exe);
        }
        return Err(failed(&err));
    }
    for file in &staged {
        commit(file).map_err(|err| failed(&err))?;
    }
    Ok(())
}

/// Takes the files out of the `.zip`. The zip crate does not write outside
/// `dest`.
#[cfg(windows)]
fn unpack(package: &Path, dest: &Path) -> io::Result<()> {
    zip::ZipArchive::new(File::open(package)?)
        .and_then(|mut zip| zip.extract(dest))
        .map_err(io::Error::other)
}

/// Takes the files out of the `.tar.gz`. The tar crate does not write
/// outside `dest`, and it keeps the file modes.
#[cfg(target_os = "linux")]
fn unpack(package: &Path, dest: &Path) -> io::Result<()> {
    tar::Archive::new(flate2::read::GzDecoder::new(File::open(package)?)).unpack(dest)
}

/// The archive holds one folder, `paper-VERSION-SYSTEM`, with the files.
#[cfg(not(target_os = "macos"))]
fn only_folder(dir: &Path) -> io::Result<PathBuf> {
    let entries = fs::read_dir(dir)?.collect::<io::Result<Vec<_>>>()?;
    match entries.as_slice() {
        [entry] if entry.file_type()?.is_dir() => Ok(entry.path()),
        _ => Err(io::Error::other("the package does not hold one folder")),
    }
}

/// The files under `dir`, as paths from `top`.
#[cfg(not(target_os = "macos"))]
fn list_files(dir: &Path, top: &Path, files: &mut Vec<PathBuf>) -> io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if entry.file_type()?.is_dir() {
            list_files(&path, top, files)?;
        } else {
            files.push(
                path.strip_prefix(top)
                    .map_err(io::Error::other)?
                    .to_path_buf(),
            );
        }
    }
    Ok(())
}

/// A new file next to the file it replaces, under a hidden name.
#[cfg(not(target_os = "macos"))]
struct Staged {
    staged: PathBuf,
    target: PathBuf,
}

/// `.NAME.TAG-PID` next to `target`.
#[cfg(not(target_os = "macos"))]
fn hidden(target: &Path, tag: &str) -> PathBuf {
    let name = target.file_name().unwrap_or_default().to_string_lossy();
    target.with_file_name(format!(".{name}.{tag}-{}", std::process::id()))
}

#[cfg(not(target_os = "macos"))]
fn stage(source: &Path, target: &Path) -> io::Result<Staged> {
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent)?;
    }
    let staged = hidden(target, "update");
    // fs::copy keeps the file mode.
    fs::copy(source, &staged)?;
    Ok(Staged {
        staged,
        target: target.to_path_buf(),
    })
}

#[cfg(not(target_os = "macos"))]
fn unstage(staged: &[Staged]) {
    for file in staged {
        let _ = fs::remove_file(&file.staged);
    }
}

/// Renames the staged file over its target. On Linux the running app keeps
/// the old file that it has mapped, such as PDFium.
#[cfg(not(target_os = "macos"))]
fn commit(file: &Staged) -> io::Result<()> {
    // Windows does not let a DLL that the app has loaded, such as PDFium,
    // be replaced or removed, but it lets one be renamed. The old file goes
    // at the next update, when nothing holds it.
    #[cfg(windows)]
    if file.target.exists() {
        remove_old(&file.target);
        let old = hidden(&file.target, "old");
        fs::rename(&file.target, &old)?;
        let _ = fs::remove_file(&old);
    }
    fs::rename(&file.staged, &file.target)
}

/// Removes the old files that earlier updates moved away from `target`.
#[cfg(windows)]
fn remove_old(target: &Path) {
    let (Some(dir), Some(name)) = (target.parent(), target.file_name()) else {
        return;
    };
    let prefix = format!(".{}.old-", name.to_string_lossy());
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        if entry.file_name().to_string_lossy().starts_with(&prefix) {
            let _ = fs::remove_file(entry.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Read as _, Write as _};
    use std::net::TcpListener;
    use std::thread;

    use super::{Package, download};

    /// Serves `body` to one request and returns its URL.
    fn serve_once(body: &'static [u8]) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/paper-pkg.zip", listener.local_addr().unwrap());
        thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = [0; 1024];
            let _ = stream.read(&mut request);
            let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n", body.len());
            stream.write_all(head.as_bytes()).unwrap();
            stream.write_all(body).unwrap();
        });
        url
    }

    #[test]
    fn keeps_a_download_only_when_its_sha256_matches() {
        let dir = tempfile::tempdir().unwrap();
        // The SHA-256 of "abc", from FIPS 180-2.
        let abc = "BA7816BF8F01CFEA414140DE5DAE2223B00361A396177A9CB410FF61F20015AD";
        let (progress, _steps) = async_channel::bounded(1);

        let good = Package {
            url: serve_once(b"abc"),
            sha256: abc.into(),
        };
        let path = download(&good, dir.path(), &progress).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"abc");

        let changed = Package {
            url: serve_once(b"abd"),
            sha256: abc.into(),
        };
        let error = download(&changed, dir.path(), &progress).unwrap_err();
        assert!(error.contains("SHA-256"), "{error}");
    }
}
