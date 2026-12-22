use anyhow::{Context, Result};
use reqwest::Client;
use std::sync::Arc;
use tokio::sync::RwLock;
use tracing::{debug, info, warn};

use crate::keyring::AuthStore;

// Standard public SoundCloud Web App Client ID
// Auto-discovered dynamically, with active tested default fallback
pub const DEFAULT_CLIENT_ID: &str = "LhtSg5xg6rKfbiBgb6ua4SevlglR3sJZ";

pub fn sanitize_token(token: &str) -> String {
    let cleaned: String = token.chars().filter(|c| !c.is_control()).collect();
    let t = cleaned.trim().trim_matches('"').trim_matches('\'');
    if let Some(rest) = t.strip_prefix("OAuth ") {
        rest.trim().to_string()
    } else {
        t.to_string()
    }
}

fn decode_base64url(input: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(input.len() * 3 / 4);
    let mut buf: u32 = 0;
    let mut bits: u8 = 0;
    for b in input.bytes() {
        let val = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'-' | b'+' => 62,
            b'_' | b'/' => 63,
            b'=' => break,
            b' ' | b'\t' | b'\r' | b'\n' => continue,
            _ => return None,
        };
        buf = (buf << 6) | (val as u32);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((buf >> bits) & 0xFF) as u8);
        }
    }
    Some(out)
}

/// Returns `true` if `token` is a JWT whose `exp` claim is already in the past (with a 30s skew buffer).
/// Non-JWT legacy SoundCloud OAuth tokens (e.g. `2-...`) return `false`.
pub fn is_jwt_expired(token: &str) -> bool {
    let t = sanitize_token(token);
    if !t.starts_with("eyJ") {
        return false;
    }
    let mut parts = t.split('.');
    let (_hdr, payload_b64, _sig) = match (parts.next(), parts.next(), parts.next(), parts.next()) {
        (Some(h), Some(p), Some(s), None) if !h.is_empty() && !p.is_empty() && !s.is_empty() => {
            (h, p, s)
        }
        _ => return false,
    };
    let decoded = match decode_base64url(payload_b64) {
        Some(bytes) => bytes,
        None => return false,
    };
    let claims: serde_json::Value = match serde_json::from_slice(&decoded) {
        Ok(v) => v,
        Err(_) => return false,
    };
    if let Some(exp) = claims.get("exp").and_then(|v| v.as_i64()) {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        return exp <= now + 30;
    }
    false
}

#[derive(Clone, Debug)]
pub struct SoundCloudSession {
    pub client_id: Arc<RwLock<String>>,
    pub oauth_token: Arc<RwLock<Option<String>>>,
    pub user_id: Arc<RwLock<Option<u64>>>,
    auth_store: AuthStore,
}

impl Default for SoundCloudSession {
    fn default() -> Self {
        Self::new()
    }
}

impl SoundCloudSession {
    pub fn new() -> Self {
        let auth_store = AuthStore::new();
        let client_id = auth_store
            .get_client_id()
            .unwrap_or(None)
            .map(|c| sanitize_token(&c))
            .filter(|c| !c.is_empty())
            .unwrap_or_else(|| DEFAULT_CLIENT_ID.to_string());
        let oauth_token = auth_store
            .get_oauth_token()
            .unwrap_or(None)
            .map(|t| sanitize_token(&t))
            .filter(|t| {
                if t.is_empty() {
                    return false;
                }
                if is_jwt_expired(t) {
                    warn!("Discarding expired saved SoundCloud JWT OAuth token at startup");
                    let _ = auth_store.clear_oauth_token();
                    return false;
                }
                true
            });

        Self {
            client_id: Arc::new(RwLock::new(client_id)),
            oauth_token: Arc::new(RwLock::new(oauth_token)),
            user_id: Arc::new(RwLock::new(None)),
            auth_store,
        }
    }

    pub async fn get_client_id(&self) -> String {
        self.client_id.read().await.clone()
    }

    pub async fn get_oauth_token(&self) -> Option<String> {
        self.oauth_token.read().await.clone()
    }

    pub async fn set_oauth_token(&self, token: &str) -> Result<()> {
        self.set_credentials(None, Some(token.to_string())).await
    }

    pub async fn set_credentials(
        &self,
        client_id: Option<String>,
        oauth_token: Option<String>,
    ) -> Result<()> {
        if let Some(ref cid) = client_id {
            let clean_cid = cid.trim();
            if !clean_cid.is_empty() {
                *self.client_id.write().await = clean_cid.to_string();
                self.auth_store.save_client_id(clean_cid)?;
            }
        }
        if let Some(ref tok) = oauth_token {
            let clean_tok = sanitize_token(tok);
            if clean_tok.is_empty() {
                *self.oauth_token.write().await = None;
                self.auth_store.clear_oauth_token()?;
            } else {
                *self.oauth_token.write().await = Some(clean_tok.clone());
                self.auth_store.save_oauth_token(&clean_tok)?;
            }
        }
        Ok(())
    }

    pub async fn clear_credentials(&self) -> Result<()> {
        *self.oauth_token.write().await = None;
        *self.user_id.write().await = None;
        self.auth_store.clear_oauth_token()?;
        Ok(())
    }

    pub async fn is_authenticated(&self) -> bool {
        self.oauth_token.read().await.is_some()
    }

    /// Automatically discovers the latest valid client_id by inspecting soundcloud.com web scripts
    pub async fn discover_client_id(&self, http: &Client) -> Result<String> {
        info!("Attempting dynamic SoundCloud Client-ID auto-discovery...");
        let resp = http
            .get("https://soundcloud.com")
            .header(
                "User-Agent",
                "Mozilla/5.0 (X11; Linux x86_64; rv:130.0) Gecko/20100101 Firefox/130.0",
            )
            .send()
            .await
            .context("Connecting to soundcloud.com for discovery")?;

        let html = resp.text().await?;

        // Find script tags: src="https://a-v2.sndcdn.com/assets/..."
        let mut script_urls = Vec::new();
        for line in html.split('\n') {
            if let Some(start) = line.find("https://a-v2.sndcdn.com/assets/") {
                let rest = &line[start..];
                if let Some(end) = rest.find(".js") {
                    let script_url = &rest[..end + 3];
                    script_urls.push(script_url.to_string());
                }
            }
        }

        debug!("Discovered {} asset script URLs", script_urls.len());

        // Probe scripts from the end (app chunks usually hold client_id)
        for url in script_urls.into_iter().rev().take(8) {
            if let Ok(script_resp) = http.get(&url).send().await
                && let Ok(script_body) = script_resp.text().await
                && let Some(cid) = extract_client_id(&script_body)
            {
                info!("Discovered valid active SoundCloud Client-ID: {}", cid);
                *self.client_id.write().await = cid.clone();
                let _ = self.auth_store.save_client_id(&cid);
                return Ok(cid);
            }
        }

        warn!("Dynamic discovery found no client_id; falling back to default");
        Ok(DEFAULT_CLIENT_ID.to_string())
    }
}

fn extract_client_id(text: &str) -> Option<String> {
    let patterns = ["client_id:\"", "client_id=\"", "client_id:'"];
    for pat in patterns {
        if let Some(idx) = text.find(pat) {
            let rest = &text[idx + pat.len()..];
            let end_quote = if pat.ends_with('\'') { '\'' } else { '"' };
            if let Some(end_idx) = rest.find(end_quote) {
                let candidate = &rest[..end_idx];
                if candidate.len() == 32 && candidate.chars().all(|c| c.is_ascii_alphanumeric()) {
                    return Some(candidate.to_string());
                }
            }
        }
    }
    None
}
