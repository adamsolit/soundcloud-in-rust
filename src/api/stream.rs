use anyhow::{Context, Result, bail};
use reqwest::Client;
use tracing::{debug, info, warn};

use crate::models::track::{StreamResolutionResponse, Track, Transcoding};

pub async fn resolve_stream_url(
    http: &Client,
    track: &Track,
    client_id: &str,
    oauth_token: Option<&str>,
) -> Result<String> {
    let transcodings = match track.media.as_ref() {
        Some(m) if !m.transcodings.is_empty() => &m.transcodings,
        _ => bail!("No valid audio transcodings found on track {}", track.id),
    };

    // Rank candidates: progressive mp3 > hls aac/mp4 > hls ogg > other
    // (DRM-encrypted HLS variants can't be decoded by mpv, so they are never candidates)
    let mut candidates: Vec<&Transcoding> = transcodings
        .iter()
        .filter(|t| !t.format.protocol.contains("encrypted"))
        .collect();
    if candidates.is_empty() {
        bail!("This track is copy-protected and only plays on soundcloud.com");
    }
    candidates.sort_by_key(|t| {
        let is_prog_mp3 = t.format.protocol == "progressive" && t.format.mime_type.contains("mpeg");
        let is_hls_mp4 = t.format.protocol == "hls"
            && (t.format.mime_type.contains("mp4") || t.format.mime_type.contains("aac"));
        let is_hls_ogg = t.format.protocol == "hls" && t.format.mime_type.contains("ogg");
        let is_mpegurl = t.format.mime_type.contains("mpegurl");

        if is_prog_mp3 {
            0
        } else if is_hls_mp4 {
            1
        } else if is_hls_ogg {
            2
        } else if !is_mpegurl {
            3
        } else {
            4
        }
    });

    let mut last_status: Option<u16> = None;
    let mut last_network_err = None;

    for transcoding in candidates {
        let base_url = &transcoding.url;
        let separator = if base_url.contains('?') { '&' } else { '?' };
        let mut request_url = format!("{}{}client_id={}", base_url, separator, client_id);
        if let Some(ref ta) = track.track_authorization
            && !ta.is_empty()
            && !request_url.contains("track_authorization=")
        {
            request_url.push_str("&track_authorization=");
            request_url.push_str(&urlencoding::encode(ta));
        }

        debug!(
            "Attempting transcoding stream: protocol={}, mime={}",
            transcoding.format.protocol, transcoding.format.mime_type
        );

        let mut req = http.get(&request_url);
        if let Some(token) = oauth_token {
            req = req.header("Authorization", format!("OAuth {}", token));
        }

        let mut resp_res = req.send().await;

        // If an expired/invalid OAuth token causes 401/403, immediately retry unauthenticated
        if let Ok(ref resp) = resp_res {
            let code = resp.status().as_u16();
            if (code == 401 || code == 403) && oauth_token.is_some() {
                warn!(
                    "Transcoding {} returned HTTP {} with OAuth token; retrying unauthenticated",
                    transcoding.format.mime_type, code
                );
                resp_res = http.get(&request_url).send().await;
            }
        }

        match resp_res {
            Ok(resp) if resp.status().is_success() => {
                if let Ok(payload) = resp.json::<StreamResolutionResponse>().await
                    && !payload.url.is_empty()
                {
                    info!(
                        "Successfully resolved playable stream URL for track {} (protocol: {}, mime: {})",
                        track.id, transcoding.format.protocol, transcoding.format.mime_type
                    );
                    return Ok(payload.url);
                }
            }
            Ok(resp) => {
                last_status = Some(resp.status().as_u16());
                warn!(
                    "Transcoding {} returned HTTP {}, trying next candidate...",
                    transcoding.format.mime_type,
                    resp.status()
                );
            }
            Err(e) => {
                warn!("Network error requesting transcoding, trying next...");
                last_network_err = Some(e);
            }
        }
    }

    if let Some(e) = last_network_err {
        return Err(e).context("Could not reach SoundCloud");
    }
    if let Some(code) = last_status {
        bail!(
            "Failed to resolve any valid stream URL for track {} (last HTTP {})",
            track.id,
            code
        )
    }
    bail!(
        "Failed to resolve any valid stream URL for track {}",
        track.id
    )
}
