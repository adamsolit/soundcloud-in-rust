use std::path::PathBuf;

/// Returns the primary application data directory:
/// - Windows: %LOCALAPPDATA%\cloudpulse
/// - Linux: $XDG_DATA_HOME/cloudpulse or ~/.local/share/cloudpulse
pub fn data_dir() -> PathBuf {
    let base = dirs::data_local_dir()
        .or_else(dirs::data_dir)
        .or_else(|| {
            #[cfg(windows)]
            {
                std::env::var_os("LOCALAPPDATA")
                    .or_else(|| std::env::var_os("APPDATA"))
                    .or_else(|| std::env::var_os("USERPROFILE"))
                    .map(PathBuf::from)
            }
            #[cfg(not(windows))]
            {
                std::env::var_os("XDG_DATA_HOME")
                    .or_else(|| std::env::var_os("HOME"))
                    .map(PathBuf::from)
            }
        })
        .unwrap_or_else(|| PathBuf::from("."));

    let dir = base.join("cloudpulse");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

/// Returns the primary config directory:
/// - Windows: %APPDATA%\cloudpulse
/// - Linux: $XDG_CONFIG_HOME/cloudpulse or ~/.config/cloudpulse
pub fn config_dir() -> PathBuf {
    let base = dirs::config_dir().unwrap_or_else(data_dir);

    let dir = base.join("cloudpulse");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

/// Returns the primary cache directory:
/// - Windows: %LOCALAPPDATA%\cloudpulse\cache
/// - Linux: $XDG_CACHE_HOME/cloudpulse or ~/.cache/cloudpulse
pub fn cache_dir() -> PathBuf {
    let base = dirs::cache_dir().unwrap_or_else(data_dir);

    let dir = base.join("cloudpulse");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

/// Returns a suitable runtime / temporary directory for IPC communication:
/// - Windows: %TEMP%
/// - Linux: $XDG_RUNTIME_DIR or /tmp
pub fn runtime_dir() -> PathBuf {
    dirs::runtime_dir()
        .or_else(|| std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from))
        .unwrap_or_else(std::env::temp_dir)
}

/// Writes `bytes` to a sibling temp file and renames it over `path`, so a crash or full disk never
/// leaves a truncated file behind. `private` creates the file readable by the current user only
/// (Unix mode 0600; on Windows the per-user profile directory's ACL already restricts access).
pub fn write_atomic(path: &std::path::Path, bytes: &[u8], private: bool) -> std::io::Result<()> {
    use std::io::Write;

    let mut tmp_name = path.file_name().unwrap_or_default().to_os_string();
    tmp_name.push(format!(".{:08x}.tmp", fastrand::u32(..)));
    let tmp = path.with_file_name(tmp_name);

    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    if private {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    #[cfg(not(unix))]
    let _ = private;

    let result = (|| {
        let mut file = opts.open(&tmp)?;
        file.write_all(bytes)?;
        if private {
            file.sync_all()?;
        }
        drop(file); // Windows cannot rename a file that is still open
        std::fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_paths_exist_and_accessible() {
        let d = data_dir();
        assert!(d.exists(), "data_dir should exist: {:?}", d);

        let cfg = config_dir();
        assert!(cfg.exists(), "config_dir should exist: {:?}", cfg);

        let c = cache_dir();
        assert!(c.exists(), "cache_dir should exist: {:?}", c);

        let r = runtime_dir();
        assert!(r.exists(), "runtime_dir should exist: {:?}", r);
    }

    #[test]
    fn write_atomic_replaces_contents_and_leaves_no_temp_files() {
        let dir = std::env::temp_dir().join(format!("cloudpulse_atomic_{}", fastrand::u64(..)));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("session.json");
        write_atomic(&file, b"one", true).unwrap();
        write_atomic(&file, b"two", true).unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), b"two");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&file).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
