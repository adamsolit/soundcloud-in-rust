use aes::cipher::{BlockDecryptMut, KeyIvInit, block_padding::Pkcs7};
use aes_gcm::{Aes256Gcm, KeyInit, Nonce, aead::Aead};
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::SystemTime;
use tracing::{debug, info};

type Aes128CbcDec = cbc::Decryptor<aes::Aes128>;

#[derive(Debug, Default, Clone)]
pub struct CookieScanReport {
    pub tokens: Vec<String>,
    pub dbs_scanned: usize,
    pub locked_browsers: Vec<String>,
    pub app_bound_v20_browsers: Vec<String>,
}

/// Scans the browser profiles of this system (native, Flatpak, Snap) for non-expired SoundCloud `oauth_token` cookies, returning tokens + actionable diagnostics.
pub fn scan_for_soundcloud_cookies_report() -> CookieScanReport {
    let mut candidate_dbs = Vec::new();
    let mut seen_paths = HashSet::new();

    // 1. Linux native Gecko & Chromium browser profile roots
    #[cfg(not(target_os = "windows"))]
    {
        let home_path = std::env::var_os("HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("USERPROFILE").map(PathBuf::from))
            .unwrap_or_else(|| PathBuf::from("."));

        let linux_roots: &[&[&str]] = &[
            // Gecko / Firefox family
            &[".config", "mozilla", "firefox"],
            &[".mozilla", "firefox"],
            &[".config", "zen"],
            &[".zen"],
            &[".config", "librewolf"],
            &[".librewolf"],
            &[".config", "floorp"],
            &[".floorp"],
            &[".config", "waterfox"],
            &[".waterfox"],
            &[".config", "mullvad-browser"],
            &[".mullvad", "mullvadbrowser"],
            // Chromium family
            &[".config", "google-chrome"],
            &[".config", "google-chrome-beta"],
            &[".config", "google-chrome-unstable"],
            &[".config", "chromium"],
            &[".config", "ungoogled-chromium"],
            &[".config", "net.imput.helium"],
            &[".config", "helium"],
            &[".config", "BraveSoftware"],
            &[".config", "microsoft-edge"],
            &[".config", "microsoft-edge-beta"],
            &[".config", "microsoft-edge-dev"],
            &[".config", "vivaldi"],
            &[".config", "vivaldi-snapshot"],
            &[".config", "opera"],
            &[".config", "opera-beta"],
            &[".config", "opera-developer"],
            &[".config", "thorium"],
            &[".config", "yandex-browser"],
            // Flatpak browsers
            &[".var", "app", "org.mozilla.firefox", ".mozilla", "firefox"],
            &[
                ".var",
                "app",
                "org.mozilla.firefox",
                ".config",
                "mozilla",
                "firefox",
            ],
            &[".var", "app", "app.zen_browser.zen", ".zen"],
            &[".var", "app", "app.zen_browser.zen", ".config", "zen"],
            &[".var", "app", "io.gitlab.librewolf-community", ".librewolf"],
            &[".var", "app", "one.ablaze.floorp", ".floorp"],
            &[
                ".var",
                "app",
                "com.google.Chrome",
                "config",
                "google-chrome",
            ],
            &[".var", "app", "org.chromium.Chromium", "config", "chromium"],
            &[
                ".var",
                "app",
                "com.brave.Browser",
                "config",
                "BraveSoftware",
            ],
            &[
                ".var",
                "app",
                "com.microsoft.Edge",
                "config",
                "microsoft-edge",
            ],
            &[".var", "app", "com.vivaldi.Vivaldi", "config", "vivaldi"],
            &[".var", "app", "com.opera.Opera", "config", "opera"],
            // Snap browsers
            &["snap", "firefox", "common", ".mozilla", "firefox"],
            &["snap", "chromium", "common", "chromium"],
            &["snap", "brave", "current", ".config", "BraveSoftware"],
            &["snap", "opera", "current", ".config", "opera"],
            &["snap", "vivaldi", "current", ".config", "vivaldi"],
        ];

        for rel in linux_roots {
            let mut p = home_path.clone();
            for seg in *rel {
                p.push(seg);
            }
            collect_sqlite_files(&p, 0, &mut seen_paths, &mut candidate_dbs);
        }
    }

    // 2. Native Windows AppData & LocalAppData profiles
    if let Some(appdata) = std::env::var_os("APPDATA").map(PathBuf::from) {
        let roaming_roots: &[&[&str]] = &[
            &["Mozilla", "Firefox", "Profiles"],
            &["zen", "Profiles"],
            &["zen"],
            &["librewolf", "Profiles"],
            &["Floorp", "Profiles"],
            &["Waterfox", "Profiles"],
            &["Opera Software", "Opera Stable"],
            &["Opera Software", "Opera GX Stable"],
            &["Opera Software", "Opera Beta"],
            &["Opera Software", "Opera Developer"],
        ];
        for rel in roaming_roots {
            let mut p = appdata.clone();
            for seg in *rel {
                p.push(seg);
            }
            collect_sqlite_files(&p, 0, &mut seen_paths, &mut candidate_dbs);
        }
    }

    if let Some(localappdata) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from) {
        let local_roots: &[&[&str]] = &[
            &["Google", "Chrome", "User Data"],
            &["Google", "Chrome Beta", "User Data"],
            &["Google", "Chrome SxS", "User Data"],
            &["Chromium", "User Data"],
            &["BraveSoftware", "Brave-Browser", "User Data"],
            &["BraveSoftware", "Brave-Browser-Beta", "User Data"],
            &["BraveSoftware", "Brave-Browser-Nightly", "User Data"],
            &["BraveSoftware", "Brave-Origin", "User Data"],
            &["Microsoft", "Edge", "User Data"],
            &["Microsoft", "Edge Beta", "User Data"],
            &["Microsoft", "Edge Dev", "User Data"],
            &["Vivaldi", "User Data"],
            &["Thorium", "User Data"],
            &["imput", "Helium", "User Data"],
            &["Helium", "User Data"],
            &["Yandex", "YandexBrowser", "User Data"],
        ];
        for rel in local_roots {
            let mut p = localappdata.clone();
            for seg in *rel {
                p.push(seg);
            }
            collect_sqlite_files(&p, 0, &mut seen_paths, &mut candidate_dbs);
        }

        // Microsoft Store packaged browsers (Firefox MSIX & Arc Browser)
        let packages_dir = localappdata.join("Packages");
        if let Ok(entries) = std::fs::read_dir(&packages_dir) {
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().to_string();
                if name.starts_with("Mozilla.Firefox_") {
                    let p = entry
                        .path()
                        .join("LocalCache")
                        .join("Roaming")
                        .join("Mozilla")
                        .join("Firefox")
                        .join("Profiles");
                    collect_sqlite_files(&p, 0, &mut seen_paths, &mut candidate_dbs);
                } else if name.starts_with("TheBrowserCompany.Arc_") {
                    let p = entry
                        .path()
                        .join("LocalCache")
                        .join("Local")
                        .join("Arc")
                        .join("User Data");
                    collect_sqlite_files(&p, 0, &mut seen_paths, &mut candidate_dbs);
                }
            }
        }
    }

    scan_databases(candidate_dbs)
}

#[cfg(not(target_os = "windows"))]
const MOUNTED_WINDOWS_USERS: &[&str] =
    &["/mnt/windows/Users", "/mnt/c/Users", "/media/windows/Users"];

/// Whether a Windows installation is mounted. Only checks that the folder exists.
#[cfg(not(target_os = "windows"))]
pub fn has_mounted_windows_profiles() -> bool {
    MOUNTED_WINDOWS_USERS.iter().any(|p| Path::new(p).is_dir())
}

/// Windows builds already scan their own profiles.
#[cfg(target_os = "windows")]
pub fn has_mounted_windows_profiles() -> bool {
    false
}

/// Scans Firefox-family profiles on a mounted Windows drive (dual boot). Those belong to another
/// system, so this only ever runs when the user explicitly asks for it.
#[cfg(not(target_os = "windows"))]
pub fn scan_mounted_windows_cookies_report() -> CookieScanReport {
    let mut candidate_dbs = Vec::new();
    let mut seen_paths = HashSet::new();
    for users_dir in MOUNTED_WINDOWS_USERS {
        let Ok(entries) = std::fs::read_dir(users_dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let roaming = entry.path().join("AppData").join("Roaming");
            for rel in &[
                ["zen", "Profiles"],
                ["Mozilla", "Firefox"],
                ["librewolf", "Profiles"],
                ["Floorp", "Profiles"],
                ["Waterfox", "Profiles"],
            ] {
                let profiles = roaming.join(rel[0]).join(rel[1]);
                collect_sqlite_files(&profiles, 0, &mut seen_paths, &mut candidate_dbs);
            }
        }
    }
    scan_databases(candidate_dbs)
}

#[cfg(target_os = "windows")]
pub fn scan_mounted_windows_cookies_report() -> CookieScanReport {
    CookieScanReport::default()
}

fn scan_databases(mut candidate_dbs: Vec<PathBuf>) -> CookieScanReport {
    // Prioritize most recently updated cookie DBs (accounting for -wal sidecar mtime)
    candidate_dbs.sort_by_key(|p| std::cmp::Reverse(effective_mtime(p)));

    debug!(
        "Scanning {} cookie databases for SoundCloud session...",
        candidate_dbs.len()
    );

    #[cfg(not(target_os = "windows"))]
    let linux_secrets = collect_linux_chromium_secrets();

    let mut report = CookieScanReport {
        dbs_scanned: candidate_dbs.len(),
        ..Default::default()
    };

    for db_path in candidate_dbs {
        let outcome = extract_tokens_from_cookies_db(
            &db_path,
            #[cfg(not(target_os = "windows"))]
            &linux_secrets,
        );
        if outcome.locked {
            let bname = friendly_browser_name(&db_path);
            if !report.locked_browsers.contains(&bname) {
                report.locked_browsers.push(bname);
            }
        }
        if outcome.saw_v20 {
            let bname = friendly_browser_name(&db_path);
            if !report.app_bound_v20_browsers.contains(&bname) {
                report.app_bound_v20_browsers.push(bname);
            }
        }
        for token in outcome.tokens {
            if !report.tokens.contains(&token) {
                info!("Found a non-expired SoundCloud session in {:?}", db_path);
                report.tokens.push(token);
            }
        }
    }

    report
}

fn effective_mtime(path: &Path) -> SystemTime {
    let mut best = std::fs::metadata(path)
        .and_then(|m| m.modified())
        .unwrap_or(SystemTime::UNIX_EPOCH);
    let mut wal = path.as_os_str().to_os_string();
    wal.push("-wal");
    if let Ok(m) = std::fs::metadata(&wal).and_then(|m| m.modified())
        && m > best
    {
        best = m;
    }
    best
}

fn friendly_browser_name(path: &Path) -> String {
    let lower = path.to_string_lossy().to_ascii_lowercase();
    if lower.contains("helium") {
        "Helium".to_string()
    } else if lower.contains("brave-origin") {
        "Brave Origin".to_string()
    } else if lower.contains("brave") {
        "Brave".to_string()
    } else if lower.contains("edge") {
        "Microsoft Edge".to_string()
    } else if lower.contains("opera gx") {
        "Opera GX".to_string()
    } else if lower.contains("opera") {
        "Opera".to_string()
    } else if lower.contains("vivaldi") {
        "Vivaldi".to_string()
    } else if lower.contains("thorium") {
        "Thorium".to_string()
    } else if lower.contains("arc") {
        "Arc".to_string()
    } else if lower.contains("chrome") {
        "Google Chrome".to_string()
    } else if lower.contains("chromium") {
        "Chromium".to_string()
    } else if lower.contains("zen") {
        "Zen Browser".to_string()
    } else if lower.contains("librewolf") {
        "LibreWolf".to_string()
    } else if lower.contains("floorp") {
        "Floorp".to_string()
    } else if lower.contains("waterfox") {
        "Waterfox".to_string()
    } else if lower.contains("firefox") {
        "Firefox".to_string()
    } else {
        "Browser".to_string()
    }
}

const SKIP_DIRS: &[&str] = &[
    "Cache",
    "Code Cache",
    "GPUCache",
    "GraphiteDawnCache",
    "DawnGraphiteCache",
    "DawnWebGPUCache",
    "GrShaderCache",
    "ShaderCache",
    "IndexedDB",
    "Service Worker",
    "Extensions",
    "Extension State",
    "Extension Rules",
    "Local Storage",
    "Session Storage",
    "File System",
    "Sync Data",
    "blob_storage",
    "storage",
    "cache2",
    "thumbnails",
    "Crashpad",
    "BrowserMetrics",
    "Safe Browsing",
    "WebStorage",
    "Sessions",
    "optimization_guide_model_store",
    "ComponentCrxCache",
    "OnDeviceHeadSuggestModel",
    "WasmTtsEngine",
];

fn collect_sqlite_files(
    base_dir: &Path,
    depth: usize,
    seen: &mut HashSet<PathBuf>,
    results: &mut Vec<PathBuf>,
) {
    if depth > 3 || !base_dir.is_dir() {
        return;
    }

    // Check direct cookie files in this directory first
    for name in &["cookies.sqlite", "Cookies"] {
        let candidate = base_dir.join(name);
        if candidate.is_file() && seen.insert(candidate.clone()) {
            results.push(candidate);
        }
    }

    let entries = match std::fs::read_dir(base_dir) {
        Ok(e) => e,
        Err(_) => return,
    };

    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let fname = entry.file_name();
        let fname_str = fname.to_string_lossy();
        if SKIP_DIRS
            .iter()
            .any(|skip| fname_str.eq_ignore_ascii_case(skip))
        {
            continue;
        }
        collect_sqlite_files(&path, depth + 1, seen, results);
    }
}

/// Copies a file using permissive Windows sharing flags so open browser DBs can still be read.
fn copy_file_shared(src: &Path, dst: &Path) -> std::io::Result<()> {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE = 0x7
        let mut reader = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(0x7)
            .open(src)?;
        let mut writer = std::fs::File::create(dst)?;
        std::io::copy(&mut reader, &mut writer)?;
        Ok(())
    }
    #[cfg(not(target_os = "windows"))]
    {
        std::fs::copy(src, dst)?;
        Ok(())
    }
}

struct DbExtractOutcome {
    tokens: Vec<String>,
    locked: bool,
    saw_v20: bool,
}

fn extract_tokens_from_cookies_db(
    path: &Path,
    #[cfg(not(target_os = "windows"))] linux_secrets: &[String],
) -> DbExtractOutcome {
    let base_name = format!("cp_cookie_check_{}.sqlite", fastrand::u64(..));
    let temp_copy = std::env::temp_dir().join(&base_name);
    let temp_wal = std::env::temp_dir().join(format!("{}-wal", base_name));
    let temp_shm = std::env::temp_dir().join(format!("{}-shm", base_name));

    let mut outcome = DbExtractOutcome {
        tokens: Vec::new(),
        locked: false,
        saw_v20: false,
    };

    if let Err(e) = copy_file_shared(path, &temp_copy) {
        debug!("Could not copy cookie DB {:?}: {}", path, e);
        #[cfg(target_os = "windows")]
        if e.raw_os_error() == Some(32) || e.raw_os_error() == Some(33) {
            outcome.locked = true;
        }
        return outcome;
    }

    // Copy WAL/SHM sidecar files if present so recently-updated cookies are visible
    let mut wal_src = path.as_os_str().to_os_string();
    wal_src.push("-wal");
    if Path::new(&wal_src).exists() {
        let _ = copy_file_shared(Path::new(&wal_src), &temp_wal);
    }
    let mut shm_src = path.as_os_str().to_os_string();
    shm_src.push("-shm");
    if Path::new(&shm_src).exists() {
        let _ = copy_file_shared(Path::new(&shm_src), &temp_shm);
    }

    let push_if_valid = |raw: &str, out: &mut Vec<String>| {
        let clean = crate::api::auth::sanitize_token(raw);
        if clean.is_empty() || !looks_like_soundcloud_token(&clean) {
            return;
        }
        if crate::api::auth::is_jwt_expired(&clean) {
            debug!("Skipping expired SoundCloud JWT cookie from {:?}", path);
            return;
        }
        if !out.contains(&clean) {
            out.push(clean);
        }
    };

    if let Ok(conn) = rusqlite::Connection::open_with_flags(
        &temp_copy,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    ) {
        // 1. Firefox / Zen / LibreWolf / Floorp / Waterfox schema (moz_cookies table)
        if let Ok(mut stmt) = conn.prepare(
            "SELECT value FROM moz_cookies
             WHERE host LIKE '%soundcloud.com%'
             AND name = 'oauth_token'
             ORDER BY lastAccessed DESC;",
        ) && let Ok(rows) = stmt.query_map([], |row| row.get::<_, String>(0))
        {
            for tok in rows.flatten() {
                push_if_valid(&tok, &mut outcome.tokens);
            }
        }

        // 2. Chromium-family schema (cookies table + meta.version for 130+ domain-hash prefix)
        let meta_version: i64 = conn
            .query_row("SELECT value FROM meta WHERE key = 'version'", [], |r| {
                r.get::<_, String>(0)
            })
            .ok()
            .and_then(|s| s.parse::<i64>().ok())
            .unwrap_or(0);

        let query_sql = "SELECT value, encrypted_value, host_key FROM cookies
             WHERE host_key LIKE '%soundcloud.com%'
             AND name = 'oauth_token'
             ORDER BY last_access_utc DESC, creation_utc DESC;";

        let fallback_sql = "SELECT value, encrypted_value, host_key FROM cookies
             WHERE host_key LIKE '%soundcloud.com%'
             AND name = 'oauth_token'
             ORDER BY creation_utc DESC;";

        if let Ok(mut stmt) = conn
            .prepare(query_sql)
            .or_else(|_| conn.prepare(fallback_sql))
        {
            let rows_collected: Vec<(String, Vec<u8>, String)> = stmt
                .query_map([], |row| {
                    let val: String = row.get(0).unwrap_or_default();
                    let enc: Vec<u8> = row.get(1).unwrap_or_default();
                    let host: String = row.get(2).unwrap_or_default();
                    Ok((val, enc, host))
                })
                .map(|it| it.flatten().collect())
                .unwrap_or_default();

            #[cfg(target_os = "windows")]
            let win_master_key = if rows_collected
                .iter()
                .any(|(v, e, _)| v.trim().is_empty() && !e.is_empty())
            {
                load_windows_chromium_master_key(path)
            } else {
                None
            };

            for (val, enc, host_key) in rows_collected {
                if !val.trim().is_empty() {
                    push_if_valid(&val, &mut outcome.tokens);
                } else if !enc.is_empty() {
                    if enc.starts_with(b"v20") {
                        debug!(
                            "Encountered Chromium v20 App-Bound Encrypted cookie in {:?} (cannot decrypt without elevation)",
                            path
                        );
                        outcome.saw_v20 = true;
                        continue;
                    }

                    #[cfg(not(target_os = "windows"))]
                    if let Some(dec) =
                        decrypt_linux_chromium_cookie(&enc, &host_key, meta_version, linux_secrets)
                    {
                        push_if_valid(&dec, &mut outcome.tokens);
                    }

                    #[cfg(target_os = "windows")]
                    if let Some(dec) = decrypt_windows_chromium_cookie(
                        &enc,
                        &host_key,
                        meta_version,
                        win_master_key.as_deref(),
                    ) {
                        push_if_valid(&dec, &mut outcome.tokens);
                    }
                }
            }
        }
    }

    let _ = std::fs::remove_file(&temp_copy);
    let _ = std::fs::remove_file(&temp_wal);
    let _ = std::fs::remove_file(&temp_shm);
    outcome
}

fn looks_like_soundcloud_token(s: &str) -> bool {
    let trimmed = s.trim();
    if trimmed.len() < 10 || trimmed.len() > 4096 {
        return false;
    }
    // SoundCloud oauth_token cookies are printable ASCII (legacy `2-...` / `0-...` or JWT `eyJ...`)
    if !trimmed.bytes().all(|b| b.is_ascii_graphic()) {
        return false;
    }
    trimmed.starts_with("2-")
        || trimmed.starts_with("0-")
        || trimmed.starts_with("1-")
        || trimmed.starts_with("eyJ")
        || trimmed.contains('-')
}

/// Strips Chromium 130+ (`meta.version >= 24`) 32-byte `SHA-256(host_key)` prefix if present
/// and validates the decoded UTF-8 cookie value.
pub fn extract_chromium_plaintext(
    plaintext: &[u8],
    host_key: &str,
    meta_version: i64,
) -> Option<String> {
    // 1. Exact SHA-256 domain hash check (Chromium 130+ / cookie DB schema v24+)
    if plaintext.len() > 32 {
        let stripped_dot = host_key.trim_start_matches('.');
        let candidates = [
            host_key.to_string(),
            stripped_dot.to_string(),
            format!(".{}", stripped_dot),
        ];
        for cand in &candidates {
            let hash = Sha256::digest(cand.as_bytes());
            if plaintext[..32] == hash[..]
                && let Ok(s) = std::str::from_utf8(&plaintext[32..])
            {
                let clean = crate::api::auth::sanitize_token(s);
                if looks_like_soundcloud_token(&clean) {
                    return Some(clean);
                }
            }
        }
    }

    // 2. Direct UTF-8 decode (Chromium < 130 or unprefixed)
    if let Ok(s) = std::str::from_utf8(plaintext) {
        let clean = crate::api::auth::sanitize_token(s);
        if looks_like_soundcloud_token(&clean) {
            return Some(clean);
        }
    }

    // 3. Fallback for schema v24+ where host_key normalization differed slightly
    if meta_version >= 24
        && plaintext.len() > 32
        && let Ok(s) = std::str::from_utf8(&plaintext[32..])
    {
        let clean = crate::api::auth::sanitize_token(s);
        if looks_like_soundcloud_token(&clean) {
            return Some(clean);
        }
    }

    None
}

/// Pure-Rust Linux Chromium AES-128-CBC decryption helper (also used by unit tests).
pub fn decrypt_linux_chromium_cookie_with_password(
    raw: &[u8],
    password: &str,
    host_key: &str,
    meta_version: i64,
) -> Option<String> {
    if raw.len() <= 3 {
        return None;
    }
    let ciphertext = if raw.starts_with(b"v10") || raw.starts_with(b"v11") {
        &raw[3..]
    } else {
        raw
    };
    if ciphertext.is_empty() || ciphertext.len() % 16 != 0 {
        return None;
    }

    let key = derive_pbkdf2_sha1_16(password.as_bytes(), b"saltysalt");
    let iv = [b' '; 16];
    let decryptor = Aes128CbcDec::new_from_slices(&key, &iv).ok()?;
    let decrypted = decryptor.decrypt_padded_vec_mut::<Pkcs7>(ciphertext).ok()?;
    extract_chromium_plaintext(&decrypted, host_key, meta_version)
}

/// Pure-Rust Windows Chromium AES-256-GCM decryption helper (also used by unit tests).
pub fn decrypt_aes256_gcm_cookie(
    raw: &[u8],
    master_key: &[u8],
    host_key: &str,
    meta_version: i64,
) -> Option<String> {
    if raw.len() <= 3 + 12 + 16 || master_key.len() != 32 {
        return None;
    }
    if !(raw.starts_with(b"v10") || raw.starts_with(b"v11")) {
        return None;
    }
    let cipher = Aes256Gcm::new_from_slice(master_key).ok()?;
    let nonce = Nonce::from_slice(&raw[3..15]);
    let plaintext = cipher.decrypt(nonce, &raw[15..]).ok()?;
    extract_chromium_plaintext(&plaintext, host_key, meta_version)
}

#[cfg(not(target_os = "windows"))]
fn collect_linux_chromium_secrets() -> Vec<String> {
    let mut secrets: Vec<String> = Vec::new();
    let mut push_secret = |s: String| {
        let trimmed = s.trim_end_matches(&['\r', '\n'][..]).to_string();
        if !trimmed.is_empty() && !secrets.contains(&trimmed) {
            secrets.push(trimmed);
        }
    };

    // 1. Secret Service (GNOME Keyring / KeePassXC / libsecret): fetch ALL Chromium-family Safe Storage keys in one shot
    if let Ok(out) = std::process::Command::new("secret-tool")
        .args([
            "search",
            "--all",
            "xdg:schema",
            "chrome_libsecret_os_crypt_password_v2",
        ])
        .output()
    {
        let combined = format!(
            "{}\n{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        for line in combined.lines() {
            if let Some(rest) = line.trim_start().strip_prefix("secret = ") {
                push_secret(rest.to_string());
            }
        }
    }

    // 2. Targeted Secret Service application lookups as fallback
    for app in &[
        "chromium",
        "chrome",
        "brave",
        "vivaldi",
        "opera",
        "microsoft-edge",
        "helium",
        "thorium",
    ] {
        if let Ok(out) = std::process::Command::new("secret-tool")
            .args(["lookup", "application", app])
            .output()
            && out.status.success()
        {
            push_secret(String::from_utf8_lossy(&out.stdout).to_string());
        }
    }

    // 3. KDE Plasma KWallet lookup
    for (folder, entry) in &[
        ("Chrome Keys", "Chrome Safe Storage"),
        ("Chromium Keys", "Chromium Safe Storage"),
        ("Brave Keys", "Brave Safe Storage"),
        ("Vivaldi Keys", "Vivaldi Safe Storage"),
        ("Opera Keys", "Opera Safe Storage"),
        ("Microsoft Edge Keys", "Microsoft Edge Safe Storage"),
    ] {
        if let Ok(out) = std::process::Command::new("kwallet-query")
            .args(["kdewallet", "-f", folder, "-r", entry])
            .output()
            && out.status.success()
        {
            let text = String::from_utf8_lossy(&out.stdout).to_string();
            if !text.contains("Failed to read entry") {
                push_secret(text);
            }
        }
    }

    // 4. Legacy keyring crate fallback
    for (service, user) in &[
        ("Chromium Safe Storage", "Chromium"),
        ("Chrome Safe Storage", "Chrome"),
        ("Brave Safe Storage", "Brave"),
    ] {
        if let Ok(entry) = keyring::Entry::new(service, user)
            && let Ok(pwd) = entry.get_password()
        {
            push_secret(pwd);
        }
    }

    debug!(
        "Collected {} Linux Chromium safe-storage key(s)",
        secrets.len()
    );
    secrets
}

#[cfg(not(target_os = "windows"))]
fn decrypt_linux_chromium_cookie(
    raw: &[u8],
    host_key: &str,
    meta_version: i64,
    keyring_secrets: &[String],
) -> Option<String> {
    if raw.starts_with(b"v10") {
        // v10 on Linux always uses hardcoded "peanuts" first
        if let Some(tok) =
            decrypt_linux_chromium_cookie_with_password(raw, "peanuts", host_key, meta_version)
        {
            return Some(tok);
        }
        for secret in keyring_secrets {
            if let Some(tok) =
                decrypt_linux_chromium_cookie_with_password(raw, secret, host_key, meta_version)
            {
                return Some(tok);
            }
        }
    } else {
        // v11 on Linux uses Secret Service / KWallet safe-storage keys first, falling back to "peanuts"
        for secret in keyring_secrets {
            if let Some(tok) =
                decrypt_linux_chromium_cookie_with_password(raw, secret, host_key, meta_version)
            {
                return Some(tok);
            }
        }
        if let Some(tok) =
            decrypt_linux_chromium_cookie_with_password(raw, "peanuts", host_key, meta_version)
        {
            return Some(tok);
        }
    }
    None
}

#[cfg(target_os = "windows")]
fn find_local_state_for_cookies(cookies_db_path: &Path) -> Option<PathBuf> {
    let mut cur = cookies_db_path.parent()?;
    for _ in 0..4 {
        let candidate = cur.join("Local State");
        if candidate.is_file() {
            return Some(candidate);
        }
        cur = match cur.parent() {
            Some(p) => p,
            None => break,
        };
    }
    None
}

#[cfg(target_os = "windows")]
fn dpapi_unprotect(encrypted: &[u8]) -> Option<Vec<u8>> {
    use std::ffi::c_void;

    #[repr(C)]
    struct DataBlob {
        cb_data: u32,
        pb_data: *mut u8,
    }

    #[link(name = "crypt32")]
    unsafe extern "system" {
        fn CryptUnprotectData(
            p_data_in: *const DataBlob,
            ppsz_data_descr: *mut *mut u16,
            p_optional_entropy: *const DataBlob,
            pv_reserved: *mut c_void,
            p_prompt_struct: *mut c_void,
            dw_flags: u32,
            p_data_out: *mut DataBlob,
        ) -> i32;
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn LocalFree(h_mem: *mut c_void) -> *mut c_void;
    }

    if encrypted.is_empty() {
        return None;
    }

    let mut input_buf = encrypted.to_vec();
    let in_blob = DataBlob {
        cb_data: input_buf.len() as u32,
        pb_data: input_buf.as_mut_ptr(),
    };
    let mut out_blob = DataBlob {
        cb_data: 0,
        pb_data: std::ptr::null_mut(),
    };

    let ok = unsafe {
        CryptUnprotectData(
            &in_blob,
            std::ptr::null_mut(),
            std::ptr::null(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            0x01, // CRYPTPROTECT_UI_FORBIDDEN
            &mut out_blob,
        )
    };
    if ok == 0 || out_blob.pb_data.is_null() {
        return None;
    }

    let slice = unsafe { std::slice::from_raw_parts(out_blob.pb_data, out_blob.cb_data as usize) };
    let out = slice.to_vec();
    unsafe {
        LocalFree(out_blob.pb_data as *mut c_void);
    }
    Some(out)
}

#[cfg(target_os = "windows")]
fn load_windows_chromium_master_key(cookies_db_path: &Path) -> Option<Vec<u8>> {
    use base64::Engine;
    let local_state_path = find_local_state_for_cookies(cookies_db_path)?;
    let text = std::fs::read_to_string(&local_state_path).ok()?;
    let json: serde_json::Value = serde_json::from_str(&text).ok()?;
    let enc_key_b64 = json.get("os_crypt")?.get("encrypted_key")?.as_str()?;
    let decoded = base64::engine::general_purpose::STANDARD
        .decode(enc_key_b64)
        .ok()?;
    let dpapi_blob = decoded.strip_prefix(b"DPAPI")?;
    let key = dpapi_unprotect(dpapi_blob)?;
    if key.len() == 32 { Some(key) } else { None }
}

#[cfg(target_os = "windows")]
fn decrypt_windows_chromium_cookie(
    raw: &[u8],
    host_key: &str,
    meta_version: i64,
    master_key: Option<&[u8]>,
) -> Option<String> {
    if raw.starts_with(b"v10") || raw.starts_with(b"v11") {
        let key = master_key?;
        return decrypt_aes256_gcm_cookie(raw, key, host_key, meta_version);
    }
    // Legacy pre-Chromium-80 direct DPAPI-encrypted cookie
    let plaintext = dpapi_unprotect(raw)?;
    extract_chromium_plaintext(&plaintext, host_key, meta_version)
}

fn sha1(data: &[u8]) -> [u8; 20] {
    let mut h0 = 0x67452301u32;
    let mut h1 = 0xefcdab89u32;
    let mut h2 = 0x98badcfeu32;
    let mut h3 = 0x10325476u32;
    let mut h4 = 0xc3d2e1f0u32;

    let len = data.len();
    let mut msg = data.to_vec();
    msg.push(0x80);
    while (msg.len() % 64) != 56 {
        msg.push(0x00);
    }
    let bit_len = (len as u64) * 8;
    msg.extend_from_slice(&bit_len.to_be_bytes());

    for chunk in msg.as_chunks::<64>().0 {
        let mut w = [0u32; 80];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }

        let mut a = h0;
        let mut b = h1;
        let mut c = h2;
        let mut d = h3;
        let mut e = h4;

        for (i, &word) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | ((!b) & d), 0x5a827999u32),
                20..=39 => (b ^ c ^ d, 0x6ed9eba1u32),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8f1bbcdcu32),
                _ => (b ^ c ^ d, 0xca62c1d6u32),
            };
            let temp = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(word);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = temp;
        }

        h0 = h0.wrapping_add(a);
        h1 = h1.wrapping_add(b);
        h2 = h2.wrapping_add(c);
        h3 = h3.wrapping_add(d);
        h4 = h4.wrapping_add(e);
    }

    let mut out = [0u8; 20];
    out[0..4].copy_from_slice(&h0.to_be_bytes());
    out[4..8].copy_from_slice(&h1.to_be_bytes());
    out[8..12].copy_from_slice(&h2.to_be_bytes());
    out[12..16].copy_from_slice(&h3.to_be_bytes());
    out[16..20].copy_from_slice(&h4.to_be_bytes());
    out
}

fn hmac_sha1(key: &[u8], msg: &[u8]) -> [u8; 20] {
    let mut k = [0u8; 64];
    if key.len() > 64 {
        let h = sha1(key);
        k[..20].copy_from_slice(&h);
    } else {
        k[..key.len()].copy_from_slice(key);
    }

    let mut i_key_pad = [0x36u8; 64];
    let mut o_key_pad = [0x5cu8; 64];
    for idx in 0..64 {
        i_key_pad[idx] ^= k[idx];
        o_key_pad[idx] ^= k[idx];
    }

    let mut inner = i_key_pad.to_vec();
    inner.extend_from_slice(msg);
    let inner_hash = sha1(&inner);

    let mut outer = o_key_pad.to_vec();
    outer.extend_from_slice(&inner_hash);
    sha1(&outer)
}

fn derive_pbkdf2_sha1_16(pwd: &[u8], salt: &[u8]) -> [u8; 16] {
    let mut salt_block = salt.to_vec();
    salt_block.extend_from_slice(&[0, 0, 0, 1]);
    let digest = hmac_sha1(pwd, &salt_block);
    let mut out = [0u8; 16];
    out.copy_from_slice(&digest[..16]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "inspects local user browser profiles without printing tokens"]
    fn test_live_local_browser_scan_redacted() {
        let report = scan_for_soundcloud_cookies_report();
        let lengths: Vec<usize> = report.tokens.iter().map(|t| t.len()).collect();
        println!(
            "dbs_scanned={} tokens_found={} token_lengths={:?} locked={:?} v20={:?}",
            report.dbs_scanned,
            report.tokens.len(),
            lengths,
            report.locked_browsers,
            report.app_bound_v20_browsers
        );
        assert!(
            report.dbs_scanned > 0,
            "Expected at least one local browser DB"
        );
        assert!(
            !report.tokens.is_empty(),
            "Expected at least one decrypted SoundCloud token"
        );
    }
}
