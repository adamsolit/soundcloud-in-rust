//! Looks for a newer release once a day.

use anyhow::{Context, Result, bail};
use std::time::Duration;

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

/// The newest release, if it is newer than this one.
pub async fn newer_version() -> Result<Option<String>> {
    #[derive(serde::Deserialize)]
    struct Release {
        tag_name: String,
    }

    let response = reqwest::Client::builder()
        .user_agent("SoundCloud-Desktop-Client")
        .timeout(Duration::from_secs(15))
        .build()?
        .get(LATEST_API)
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
    let current = parse_version(env!("CARGO_PKG_VERSION"));
    Ok(parse_version(&release.tag_name)
        .filter(|latest| Some(*latest) > current)
        .map(|(major, minor, patch)| format!("{major}.{minor}.{patch}")))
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
