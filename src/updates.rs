//! Looks for a newer release once a day, and installs it when the user wants to.

use anyhow::{Context, Result, bail};
use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
const USER_AGENT: &str = "SoundCloud-Desktop-Client";
/// The program's name in the packages.
const PROGRAM: &str = if cfg!(target_os = "windows") {
    "soundcloud.exe"
} else {
    "soundcloud"
};
/// Next to the program, while updating and until the next start.
const FOLDER: &str = ".soundcloud-update";
/// Every version must answer this with `version_line`, or it can't be updated to.
const VERSION_FLAG: &str = "--version";
#[cfg(not(unix))]
const WAIT_FOR: &str = "CLOUDPULSE_WAIT_FOR";

const LATEST_API: &str =
    "https://api.github.com/repos/adamsolit/soundcloud-in-rust/releases/latest";
pub const DOWNLOAD_PAGE: &str = "https://github.com/adamsolit/soundcloud-in-rust/releases/latest";
/// Setting: look for new versions.
pub const SETTING: &str = "check_updates";
const LAST_CHECK: &str = "last_update_check";
const INTERVAL_SECS: i64 = 24 * 60 * 60;

type Version = (u64, u64, u64);

/// Reads `v1.2.3` or `1.2.3`. Anything else, such as a test release, is ignored.
fn parse_version(tag: &str) -> Option<Version> {
    let mut parts = tag.trim().trim_start_matches('v').split('.');
    let mut next = || parts.next()?.parse().ok();
    let version = (next()?, next()?, next()?);
    parts.next().is_none().then_some(version)
}

/// Whether a check is due. Also records that it happened.
pub fn begin_check(db: &crate::db::Database) -> bool {
    if !db.get_bool_setting(SETTING, true) {
        return false;
    }
    let now = chrono::Utc::now().timestamp();
    let last = db
        .get_setting(LAST_CHECK)
        .ok()
        .flatten()
        .and_then(|s| s.parse::<i64>().ok())
        .unwrap_or(0);
    // A clock that was set back must not stop the checks for good
    if (0..INTERVAL_SECS).contains(&(now - last)) {
        return false;
    }
    let _ = db.set_setting(LAST_CHECK, &now.to_string());
    true
}

/// A release newer than this one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Update {
    pub version: String,
    /// What is new, one line each.
    pub notes: Vec<String>,
    /// `None` if the release has nothing for this system, or not yet.
    pub package: Option<Package>,
}

/// An archive with the app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Package {
    name: String,
    url: String,
    pub size: u64,
    sha256: String,
}

#[derive(serde::Deserialize)]
struct Release {
    tag_name: String,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    assets: Vec<Asset>,
}

#[derive(serde::Deserialize)]
struct Asset {
    name: String,
    browser_download_url: String,
    size: u64,
    digest: Option<String>,
}

fn latest_api() -> String {
    // Lets tests run a whole update. Not in releases, where nothing may redirect updates
    #[cfg(debug_assertions)]
    if let Ok(url) = std::env::var("CLOUDPULSE_TEST_RELEASE") {
        return url;
    }
    LATEST_API.to_string()
}

/// The newest release, if it is newer than this one.
pub async fn newer_version() -> Result<Option<Update>> {
    let response = reqwest::Client::builder()
        .user_agent(USER_AGENT)
        .timeout(Duration::from_secs(15))
        .build()?
        .get(latest_api())
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
        .context("Asking for the latest release")?;
    if !response.status().is_success() {
        bail!("Release check failed: HTTP {}", response.status());
    }
    let release: Release = response
        .json()
        .await
        .context("Reading the latest release")?;
    Ok(read_release(
        release,
        VERSION,
        std::env::consts::OS,
        std::env::consts::ARCH,
    ))
}

fn read_release(release: Release, current: &str, os: &str, arch: &str) -> Option<Update> {
    let latest = parse_version(&release.tag_name)?;
    if Some(latest) <= parse_version(current) {
        return None;
    }
    let extension = if os == "windows" { "zip" } else { "tar.gz" };
    let ending = format!("-{os}-{arch}.{extension}");
    let package = release.assets.into_iter().find_map(|asset| {
        // Without a checksum there is no telling whether the download is what was published
        let sha256 = asset.digest?.strip_prefix("sha256:")?.to_lowercase();
        asset.name.ends_with(&ending).then_some(Package {
            name: asset.name,
            url: asset.browser_download_url,
            size: asset.size,
            sha256,
        })
    });
    Some(Update {
        version: format!("{}.{}.{}", latest.0, latest.1, latest.2),
        notes: read_notes(release.body.as_deref().unwrap_or_default()),
        package,
    })
}

/// The list under the "What's New" heading, without its Markdown.
fn read_notes(body: &str) -> Vec<String> {
    const MAX_NOTES: usize = 8;
    body.lines()
        .skip_while(|line| {
            let line = line.to_lowercase().replace('\u{2019}', "'");
            !(line.starts_with('#') && line.contains("what's new"))
        })
        .skip(1)
        .take_while(|line| !line.starts_with('#'))
        .filter_map(|line| {
            let line = line.trim();
            line.strip_prefix("- ").or_else(|| line.strip_prefix("* "))
        })
        .map(plain_text)
        .filter(|line| !line.is_empty())
        .take(MAX_NOTES)
        .collect()
}

/// Drops emphasis and the source files named in brackets, like "(`src/app.rs`)".
fn plain_text(markdown: &str) -> String {
    let mut text = markdown.to_string();
    while let Some(start) = text.find(" (`") {
        let Some(length) = text[start..].find(')') else {
            break;
        };
        text.replace_range(start..=start + length, "");
    }
    text.replace("**", "").replace('`', "").trim().to_string()
}

/// Why an update can't be installed, when the user can do something about it.
#[derive(Debug)]
pub struct ReadOnly;

impl std::fmt::Display for ReadOnly {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(if cfg!(target_os = "windows") {
            "SoundCloud isn't allowed to change the folder it is in. Move that folder somewhere \
             else, such as your desktop, and try again."
        } else {
            "SoundCloud isn't allowed to replace itself. It was probably installed by your \
             system's package manager, which also updates it."
        })
    }
}

impl std::error::Error for ReadOnly {}

/// Keeps the cleaning after a start away from a download.
static UPDATING: AtomicBool = AtomicBool::new(false);

/// An update in progress. Everything happens in a folder next to the app, so that the last step
/// only renames files, which either works at once or not at all.
pub struct Installation {
    /// The running program.
    exe: PathBuf,
    folder: PathBuf,
}

impl Installation {
    /// Fails with `ReadOnly` if the app can't be changed. Blocking, like everything here but
    /// `download`.
    pub fn begin() -> Result<Self> {
        UPDATING.store(true, Ordering::SeqCst);
        let installation = Self::at(running_exe()?)?;
        installation.discard();
        std::fs::create_dir(&installation.folder).map_err(|e| match e.kind() {
            ErrorKind::PermissionDenied | ErrorKind::ReadOnlyFilesystem => {
                anyhow::Error::new(ReadOnly)
            }
            _ => anyhow::Error::new(e).context("Creating a folder for the update"),
        })?;
        Ok(installation)
    }

    fn at(exe: PathBuf) -> Result<Self> {
        let parent = exe.parent().context("The app is not in a folder")?;
        let folder = parent.join(FOLDER);
        Ok(Self { exe, folder })
    }

    /// Removes what was downloaded.
    pub fn discard(&self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }

    /// Downloads and checks the package. `received` counts the bytes.
    pub async fn download(&self, package: &Package, received: &AtomicU64) -> Result<()> {
        use sha2::{Digest, Sha256};
        use tokio::io::AsyncWriteExt;

        // No limit on the whole download, which may be large, only on a connection gone silent
        let mut response = reqwest::Client::builder()
            .user_agent(USER_AGENT)
            .connect_timeout(Duration::from_secs(15))
            .read_timeout(Duration::from_secs(30))
            .build()?
            .get(&package.url)
            .send()
            .await?
            .error_for_status()?;
        let mut file = tokio::fs::File::create(self.archive(package)).await?;
        let mut hash = Sha256::new();
        let mut size = 0;
        while let Some(chunk) = response.chunk().await? {
            size += chunk.len() as u64;
            if size > package.size {
                break;
            }
            hash.update(&chunk);
            file.write_all(&chunk).await?;
            received.store(size, Ordering::Relaxed);
        }
        file.sync_all().await?;
        let sha256: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
        if size != package.size || sha256 != package.sha256 {
            bail!("The download is damaged");
        }
        Ok(())
    }

    fn archive(&self, package: &Package) -> PathBuf {
        // The name comes from the network: only its ending is used
        self.folder.join(if package.name.ends_with(".zip") {
            "package.zip"
        } else {
            "package.tar.gz"
        })
    }

    /// Unpacks the download, makes sure it starts on this computer, and puts it in place of the
    /// running app. If anything fails, the app stays as it was. Returns the program to start.
    pub fn install(&self, package: &Package, version: &str) -> Result<PathBuf> {
        let new = self.folder.join("new");
        std::fs::create_dir(&new)?;
        unpack(&self.archive(package), &new)?;
        let _ = std::fs::remove_file(self.archive(package));
        let root = find_app(&new)?;
        check_it_starts(&root.join(PROGRAM), version)?;

        let old = self.folder.join("old");
        let here = self.exe.parent().context("The app is not in a folder")?;
        if cfg!(target_os = "windows") {
            let files: Vec<_> = files_in(&root)?
                .into_iter()
                .map(|file| (root.join(&file), here.join(&file), old.join(&file)))
                .collect();
            swap(&files)?;
            Ok(here.join(PROGRAM))
        } else {
            // The program is all there is, and it may have been given another name
            swap(&[(root.join(PROGRAM), self.exe.clone(), old.join(PROGRAM))])?;
            Ok(self.exe.clone())
        }
    }
}

/// The program this process was started from.
fn running_exe() -> Result<PathBuf> {
    let exe = std::env::current_exe().context("Finding the app")?;
    // How Linux names a program that was replaced while running
    Ok(
        match exe.to_str().and_then(|s| s.strip_suffix(" (deleted)")) {
            Some(path) => PathBuf::from(path),
            None => exe,
        },
    )
}

fn quiet_command(program: impl AsRef<std::ffi::OsStr>) -> Command {
    #[allow(unused_mut)]
    let mut command = Command::new(program);
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    command
}

/// Windows has come with a `tar` that also reads zip files since 2018.
fn unpack(archive: &Path, into: &Path) -> Result<()> {
    let tar = if cfg!(target_os = "windows") {
        // By its full path: another `tar` may come first, and would not know zip files
        let system = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
        PathBuf::from(system).join("System32").join("tar.exe")
    } else {
        PathBuf::from("tar")
    };
    let output = quiet_command(tar)
        .arg("-xf")
        .arg(archive)
        .arg("-C")
        .arg(into)
        .stdin(Stdio::null())
        .output()
        .context("Starting tar")?;
    if !output.status.success() {
        bail!(
            "Unpacking failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    Ok(())
}

/// The folder with the program: the archive's top level, or the one folder in it.
fn find_app(unpacked: &Path) -> Result<PathBuf> {
    let inside = std::fs::read_dir(unpacked)?.flatten().map(|e| e.path());
    std::iter::once(unpacked.to_path_buf())
        .chain(inside)
        .find(|folder| folder.join(PROGRAM).is_file())
        .context("The package doesn't contain the app")
}

/// An update built for a newer system, or missing a library, must never replace a working app.
fn check_it_starts(program: &Path, version: &str) -> Result<()> {
    // Virus scanners look through the new files first, which can take a while
    const PATIENCE: Duration = Duration::from_secs(60);

    let mut child = quiet_command(program)
        .arg(VERSION_FLAG)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .context("The new version doesn't run on this computer")?;
    let started = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if started.elapsed() > PATIENCE {
            let _ = child.kill();
            let _ = child.wait();
            bail!("The new version doesn't start on this computer");
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    let mut answer = String::new();
    if let Some(mut out) = child.stdout.take() {
        let _ = out.read_to_string(&mut answer);
    }
    if !status.success() || answer.trim() != version_line(version) {
        bail!("The new version doesn't run on this computer ({status})");
    }
    Ok(())
}

fn version_line(version: &str) -> String {
    format!("SoundCloud {version}")
}

/// Every file below `folder`, relative to it.
fn files_in(folder: &Path) -> Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    let mut folders = vec![PathBuf::new()];
    while let Some(relative) = folders.pop() {
        for entry in std::fs::read_dir(folder.join(&relative))? {
            let entry = entry?;
            let path = relative.join(entry.file_name());
            if entry.file_type()?.is_dir() {
                folders.push(path);
            } else {
                files.push(path);
            }
        }
    }
    Ok(files)
}

/// Puts each new file in its place and the file that was there aside: (new, place, aside). Only
/// renames, because Windows doesn't let a running program's files be overwritten or deleted.
/// Undoes everything if one fails.
fn swap(files: &[(PathBuf, PathBuf, PathBuf)]) -> Result<()> {
    let mut done: Vec<(&Path, &Path)> = Vec::new();
    let result = files.iter().try_for_each(|(new, place, aside)| {
        let step = |from: &Path, to: &Path| -> Result<()> {
            if let Some(parent) = to.parent() {
                std::fs::create_dir_all(parent)?;
            }
            rename(from, to).with_context(|| format!("Replacing {}", place.display()))
        };
        if place.symlink_metadata().is_ok() {
            step(place, aside)?;
            done.push((place, aside));
        }
        step(new, place)?;
        done.push((new, place));
        Ok(())
    });
    if result.is_err() {
        for (from, to) in done.into_iter().rev() {
            if let Err(e) = rename(to, from) {
                tracing::error!("Could not put {} back: {e}", from.display());
            }
        }
    }
    result
}

/// Virus scanners on Windows hold on to new files for a moment.
fn rename(from: &Path, to: &Path) -> std::io::Result<()> {
    let mut attempts = if cfg!(target_os = "windows") { 20 } else { 1 };
    loop {
        attempts -= 1;
        match std::fs::rename(from, to) {
            Err(_) if attempts > 0 => std::thread::sleep(Duration::from_millis(100)),
            result => return result,
        }
    }
}

/// Starts the updated app in place of this one, which must have saved everything.
pub fn restart(program: &Path) -> ! {
    let mut command = Command::new(program);
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        // Becomes the new version, so the two never run side by side
        let error = command.exec();
        tracing::error!("Could not start the new version: {error}");
    }
    #[cfg(not(unix))]
    {
        // A second copy only shows the first one's window, so it has to wait for the end of this
        command.env(WAIT_FOR, std::process::id().to_string());
        // Chosen by this process for itself
        if crate::crash::chose_graphics() {
            command.env_remove("GSK_RENDERER").env_remove("GDK_DEBUG");
        }
        if let Some(folder) = program.parent() {
            command.current_dir(folder);
        }
        if let Err(e) = command.spawn() {
            tracing::error!("Could not start the new version: {e}");
        }
    }
    std::process::exit(0)
}

/// Call first in `main`. Answers the check done before an update, and after one waits for the old
/// version to end. Returns `false` if the program should end.
pub fn on_start() -> bool {
    if std::env::args().nth(1).as_deref() == Some(VERSION_FLAG) {
        println!("{}", version_line(VERSION));
        return false;
    }
    #[cfg(target_os = "windows")]
    if let Some(process) = std::env::var_os(WAIT_FOR) {
        // SAFETY: no other thread exists yet
        unsafe { std::env::remove_var(WAIT_FOR) };
        if let Some(id) = process.to_str().and_then(|id| id.parse().ok()) {
            wait_for_end(id);
        }
    }
    true
}

#[cfg(target_os = "windows")]
fn wait_for_end(process: u32) {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{
        OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject,
    };
    const PATIENCE_MS: u32 = 15_000;
    // SAFETY: the handle is checked, used and closed here
    unsafe {
        let handle = OpenProcess(PROCESS_SYNCHRONIZE, 0, process);
        if !handle.is_null() {
            WaitForSingleObject(handle, PATIENCE_MS);
            CloseHandle(handle);
        }
    }
}

/// Removes the previous version after an update. Blocking.
pub fn clean_up() {
    if !UPDATING.load(Ordering::SeqCst) {
        discard_download();
    }
}

/// Removes what a cancelled update left. Blocking.
pub fn discard_download() {
    if let Ok(installation) = running_exe().and_then(Installation::at) {
        installation.discard();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_compare_by_number() {
        assert_eq!(parse_version("v1.2.10"), Some((1, 2, 10)));
        assert!(parse_version("1.2.10") > parse_version("v1.2.9"));
        assert_eq!(parse_version("v2.0.0-beta"), None);
        assert_eq!(parse_version("nightly"), None);
    }

    fn release(assets: &[&str]) -> Release {
        Release {
            tag_name: "v3.1.0".into(),
            body: None,
            assets: assets
                .iter()
                .map(|name| Asset {
                    name: name.to_string(),
                    browser_download_url: format!("https://example.test/{name}"),
                    size: 5,
                    digest: Some("sha256:AB".into()),
                })
                .collect(),
        }
    }

    #[test]
    fn picks_the_package_for_this_system() {
        let names = [
            "soundcloud-v3.1.0-linux-x86_64.tar.gz",
            "soundcloud-v3.1.0-windows-x86_64.zip",
            "soundcloud.exe",
        ];
        let pick = |os, arch| {
            let update = read_release(release(&names), "3.0.9", os, arch).unwrap();
            assert_eq!(update.version, "3.1.0");
            update.package.map(|p| p.name)
        };
        assert_eq!(pick("linux", "x86_64").as_deref(), Some(names[0]));
        assert_eq!(pick("windows", "x86_64").as_deref(), Some(names[1]));
        assert_eq!(pick("linux", "aarch64"), None);
        assert!(read_release(release(&names), "3.1.0", "linux", "x86_64").is_none());
        assert!(read_release(release(&names), "3.2.0", "linux", "x86_64").is_none());

        let mut unchecked = release(&names);
        unchecked.assets.iter_mut().for_each(|a| a.digest = None);
        let update = read_release(unchecked, "3.0.9", "linux", "x86_64").unwrap();
        assert_eq!(update.package, None);
    }

    #[test]
    fn notes_are_plain_text() {
        let body = "# App\r\n- not this\r\n## What's New in `v3`\r\n\r\n\
            - **Faster**: Opens at once (`src/a.rs`).\r\n- Plain `code`\r\n\r\n---\r\n\
            ## Quick Start\r\n- nor this";
        assert_eq!(read_notes(body), ["Faster: Opens at once.", "Plain code"]);
        assert!(read_notes("Nothing here").is_empty());
    }

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("cloudpulse_{name}_{:08x}", fastrand::u32(..)));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// (new, place, aside) for files named `names`, with the new ones written.
    fn plan(dir: &Path, names: &[&str]) -> Vec<(PathBuf, PathBuf, PathBuf)> {
        for name in names {
            let new = dir.join("new").join(name);
            std::fs::create_dir_all(new.parent().unwrap()).unwrap();
            std::fs::write(new, "new").unwrap();
        }
        let mut files = files_in(&dir.join("new")).unwrap();
        files.sort();
        files
            .into_iter()
            .map(|f| {
                let at = |folder: &str| dir.join(folder).join(&f);
                (at("new"), at("app"), at("old"))
            })
            .collect()
    }

    #[test]
    fn swapping_replaces_adds_and_keeps_other_files() {
        let dir = temp_dir("swap");
        std::fs::create_dir_all(dir.join("app/lib")).unwrap();
        for file in ["a.dll", "lib/b.dll", "my notes.txt"] {
            std::fs::write(dir.join("app").join(file), "old").unwrap();
        }
        swap(&plan(&dir, &["a.dll", "lib/b.dll", "lib/extra/c.dll"])).unwrap();
        let read = |path: &str| std::fs::read_to_string(dir.join(path)).unwrap();
        assert_eq!(read("app/a.dll"), "new");
        assert_eq!(read("app/lib/b.dll"), "new");
        assert_eq!(read("app/lib/extra/c.dll"), "new");
        assert_eq!(read("app/my notes.txt"), "old");
        assert_eq!(read("old/lib/b.dll"), "old");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_failed_swap_changes_nothing() {
        let dir = temp_dir("rollback");
        std::fs::create_dir_all(dir.join("app")).unwrap();
        std::fs::write(dir.join("app/a.dll"), "old").unwrap();
        // A file where a folder is needed makes the last step fail
        std::fs::write(dir.join("app/z"), "old").unwrap();
        assert!(swap(&plan(&dir, &["a.dll", "b.dll", "z/c.dll"])).is_err());
        let read = |path: &str| std::fs::read_to_string(dir.join(path)).unwrap();
        assert_eq!(read("app/a.dll"), "old");
        assert_eq!(read("app/z"), "old");
        assert!(!dir.join("app/b.dll").exists());
        assert_eq!(read("new/b.dll"), "new");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    #[cfg(unix)]
    fn only_a_version_that_starts_is_accepted() {
        use std::os::unix::fs::PermissionsExt;
        let dir = temp_dir("starts");
        let program = |name: &str, script: &str| {
            let path = dir.join(name);
            std::fs::write(&path, format!("#!/bin/sh\n{script}\n")).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
            path
        };
        let good = program("good", "echo SoundCloud 3.1.0");
        assert!(check_it_starts(&good, "3.1.0").is_ok());
        assert!(check_it_starts(&good, "3.2.0").is_err());
        let broken = program("broken", "echo SoundCloud 3.1.0; exit 127");
        assert!(check_it_starts(&broken, "3.1.0").is_err());
        assert!(check_it_starts(&dir.join("missing"), "3.1.0").is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn checks_once_a_day_and_only_when_wanted() {
        let db = crate::db::Database::new_in_memory().unwrap();
        assert!(begin_check(&db));
        assert!(!begin_check(&db));
        db.set_setting(LAST_CHECK, "1000").unwrap();
        db.set_bool_setting(SETTING, false).unwrap();
        assert!(!begin_check(&db));
        db.set_bool_setting(SETTING, true).unwrap();
        assert!(begin_check(&db));
    }
}
