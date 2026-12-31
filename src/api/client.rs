use anyhow::{Context, Result, bail};
use reqwest::Client;
use std::time::Duration;
use tracing::{debug, info, warn};

use crate::api::auth::SoundCloudSession;
use crate::api::stream::resolve_stream_url;
use crate::api::upload::{TrackUploadMetadata, UploadProgress, upload_track};
use crate::api::waveform::fetch_waveform_samples;
use crate::models::{
    Comment, CreatePlaylistPayload, Playlist, SearchFilter, SearchResultItem, SearchResults, Track,
    UserProfile,
};

const API_V2_BASE: &str = "https://api-v2.soundcloud.com";
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// Longest silence tolerated while waiting for a response or its next chunk.
const READ_TIMEOUT: Duration = Duration::from_secs(20);

/// A synced remote list. When `complete` is false (page limit, or a later page failed) the items
/// are only a prefix, so callers must merge them and never treat absent entries as removed.
#[derive(Debug, Clone)]
pub struct Synced<T> {
    pub items: Vec<T>,
    pub complete: bool,
}

#[derive(serde::Deserialize)]
struct TrackPage {
    #[serde(default, deserialize_with = "crate::models::lenient_vec")]
    collection: Vec<Track>,
    next_href: Option<String>,
}

/// Whether both lists hold the same tracks, in any order.
fn same_tracks(current: impl Iterator<Item = u64>, wanted: &[u64]) -> bool {
    let mut current: Vec<u64> = current.collect();
    let mut wanted = wanted.to_vec();
    current.sort_unstable();
    wanted.sort_unstable();
    current == wanted
}

/// `next_href` values are full URLs, while `get_public_api` takes the part after the host.
fn relative_path(path_or_url: &str) -> &str {
    path_or_url.strip_prefix(API_V2_BASE).unwrap_or(path_or_url)
}

/// Whether an error means "no connection" rather than "SoundCloud said no".
pub fn is_network_error(err: &anyhow::Error) -> bool {
    err.chain().any(|cause| {
        cause
            .downcast_ref::<reqwest::Error>()
            .is_some_and(|e| e.is_connect() || e.is_timeout() || e.is_body())
    })
}

/// Whether SoundCloud rejected the saved session.
pub fn is_unauthorized(err: &anyhow::Error) -> bool {
    err.chain().any(|cause| cause.to_string().contains("401"))
}

#[derive(Clone)]
pub struct SoundCloudClient {
    http: Client,
    /// Uploads: no read timeout, because the server stays silent while a large body is sent.
    upload_http: Client,
    pub session: SoundCloudSession,
}

impl Default for SoundCloudClient {
    fn default() -> Self {
        Self::new()
    }
}

impl SoundCloudClient {
    pub fn new() -> Self {
        let builder = || {
            Client::builder()
                .user_agent(
                    "Mozilla/5.0 (X11; Linux x86_64; rv:130.0) Gecko/20100101 Firefox/130.0",
                )
                .tcp_nodelay(true)
                .connect_timeout(CONNECT_TIMEOUT)
        };

        Self {
            http: builder()
                .read_timeout(READ_TIMEOUT)
                .build()
                .unwrap_or_default(),
            upload_http: builder().build().unwrap_or_default(),
            session: SoundCloudSession::new(),
        }
    }

    pub async fn ensure_valid_client_id(&self) -> Result<String> {
        let current = self.session.get_client_id().await;
        if current.is_empty() {
            self.session.discover_client_id(&self.http).await
        } else {
            Ok(current)
        }
    }

    /// Executes a public-readable GET against SoundCloud API v2.
    /// Sends OAuth when available, immediately falls back to unauthenticated on HTTP 401
    /// (so an expired OAuth token never breaks discovery, search, or playback), and heals
    /// `client_id` dynamically if the unauthenticated request also returns HTTP 401.
    async fn get_public_api(
        &self,
        path_and_query: &str,
        accept_lang: bool,
    ) -> Result<reqwest::Response> {
        let build_url = |cid: &str| {
            let sep = if path_and_query.contains('?') {
                '&'
            } else {
                '?'
            };
            format!(
                "{}/{}{}client_id={}",
                API_V2_BASE,
                path_and_query.trim_start_matches('/'),
                sep,
                cid
            )
        };

        let send_req = |url: String, token: Option<&str>| {
            let mut req = self.http.get(&url);
            if accept_lang {
                req = req.header("Accept-Language", "ar,en-US;q=0.8,en;q=0.5");
            }
            if let Some(t) = token {
                req = req.header("Authorization", format!("OAuth {}", t));
            }
            req.send()
        };

        let client_id = self.ensure_valid_client_id().await?;
        let oauth_token = self.session.get_oauth_token().await;
        let url = build_url(&client_id);
        debug!("Public API GET: {}", path_and_query);

        let mut resp = send_req(url.clone(), oauth_token.as_deref())
            .await
            .with_context(|| format!("GET {}", path_and_query))?;

        if resp.status().as_u16() == 401 && oauth_token.is_some() {
            warn!(
                "Endpoint '{}' returned 401 with OAuth token; retrying unauthenticated",
                path_and_query
            );
            resp = send_req(url, None)
                .await
                .with_context(|| format!("GET {} (unauthenticated fallback)", path_and_query))?;
        }

        if resp.status().as_u16() == 401 {
            info!(
                "Client ID returned 401 on '{}'; auto-healing dynamically from soundcloud.com assets...",
                path_and_query
            );
            let fresh_cid = self.session.discover_client_id(&self.http).await?;
            let healed_url = build_url(&fresh_cid);
            resp = send_req(healed_url, None)
                .await
                .with_context(|| format!("GET {} (healed client_id)", path_and_query))?;
        }

        Ok(resp)
    }

    /// Fetches trending / discovery tracks, personalized when authenticated
    pub async fn get_charts(
        &self,
        genre: &str,
        limit: usize,
        _offset: usize,
    ) -> Result<Vec<Track>> {
        if genre == "my_stream" && self.session.is_authenticated().await {
            if let Ok(stream) = self.get_my_stream(limit).await
                && !stream.is_empty()
            {
                return Ok(stream);
            }
            if let Ok(mixed) = self.get_mixed_selections().await
                && !mixed.is_empty()
            {
                return Ok(mixed);
            }
        }

        if genre == "mixed_for_you"
            && let Ok(mixed) = self.get_mixed_selections().await
            && !mixed.is_empty()
        {
            return Ok(mixed);
        }

        let query = match genre {
            "my_stream" | "all" | "trending" | "" => "trending",
            other => other,
        };
        self.search_tracks(query, limit).await
    }

    /// Fetches algorithmic mixed selections & personalized discovery from SoundCloud
    pub async fn get_mixed_selections(&self) -> Result<Vec<Track>> {
        let resp = self
            .get_public_api("mixed-selections", true)
            .await
            .context("Fetching mixed selections")?;
        if !resp.status().is_success() {
            bail!("Failed to fetch mixed selections: HTTP {}", resp.status());
        }

        let body: serde_json::Value = resp.json().await.context("Parsing mixed selections JSON")?;
        let mut track_ids = Vec::new();

        if let Some(sections) = body.get("collection").and_then(|c| c.as_array()) {
            for section in sections {
                if let Some(items) = section
                    .get("items")
                    .and_then(|i| i.get("collection"))
                    .and_then(|c| c.as_array())
                {
                    for item in items {
                        if item.get("kind").and_then(|k| k.as_str()) == Some("track") {
                            if let Some(id) = item.get("id").and_then(|id| id.as_u64())
                                && !track_ids.contains(&id)
                            {
                                track_ids.push(id);
                            }
                        } else if let Some(tracks) = item.get("tracks").and_then(|t| t.as_array()) {
                            for t in tracks.iter().take(6) {
                                if let Some(id) = t.get("id").and_then(|id| id.as_u64())
                                    && !track_ids.contains(&id)
                                {
                                    track_ids.push(id);
                                }
                            }
                        }
                    }
                }
                if track_ids.len() >= 35 {
                    break;
                }
            }
        }

        if track_ids.is_empty() {
            return Ok(Vec::new());
        }

        self.get_tracks_bulk(&track_ids).await
    }

    /// Search across SoundCloud with filters and personalized relevance
    pub async fn search(
        &self,
        query: &str,
        filter: SearchFilter,
        limit: usize,
    ) -> Result<SearchResults> {
        let endpoint = match filter {
            SearchFilter::All => "search",
            SearchFilter::Tracks => "search/tracks",
            SearchFilter::Playlists => "search/playlists_without_albums",
            SearchFilter::Users => "search/users",
        };

        let encoded_query = urlencoding::encode(query);
        let path_q = format!("{}?q={}&limit={}", endpoint, encoded_query, limit);
        self.search_page(&path_q, filter).await
    }

    /// Loads one page of search results: the first, or one named by an earlier `next_href`.
    pub async fn search_page(&self, path_q: &str, filter: SearchFilter) -> Result<SearchResults> {
        let path_q = relative_path(path_q);
        let resp = self
            .get_public_api(path_q, true)
            .await
            .context("Executing search")?;

        if !resp.status().is_success() {
            bail!("Search failed with status: {}", resp.status());
        }

        match filter {
            SearchFilter::Tracks => {
                #[derive(serde::Deserialize)]
                struct TrackSearchResp {
                    #[serde(default, deserialize_with = "crate::models::lenient_vec")]
                    collection: Vec<Track>,
                    next_href: Option<String>,
                }
                let body: TrackSearchResp =
                    resp.json().await.context("Parsing track search JSON")?;
                let collection = body
                    .collection
                    .into_iter()
                    .map(SearchResultItem::Track)
                    .collect();
                Ok(SearchResults {
                    collection,
                    next_href: body.next_href,
                    total_results: None,
                })
            }
            SearchFilter::Playlists => {
                #[derive(serde::Deserialize)]
                struct PlaylistSearchResp {
                    #[serde(default, deserialize_with = "crate::models::lenient_vec")]
                    collection: Vec<Playlist>,
                    next_href: Option<String>,
                }
                let body: PlaylistSearchResp =
                    resp.json().await.context("Parsing playlist search JSON")?;
                let collection = body
                    .collection
                    .into_iter()
                    .map(SearchResultItem::Playlist)
                    .collect();
                Ok(SearchResults {
                    collection,
                    next_href: body.next_href,
                    total_results: None,
                })
            }
            SearchFilter::Users => {
                #[derive(serde::Deserialize)]
                struct UserSearchResp {
                    #[serde(default, deserialize_with = "crate::models::lenient_vec")]
                    collection: Vec<UserProfile>,
                    next_href: Option<String>,
                }
                let body: UserSearchResp = resp.json().await.context("Parsing user search JSON")?;
                let collection = body
                    .collection
                    .into_iter()
                    .map(SearchResultItem::User)
                    .collect();
                Ok(SearchResults {
                    collection,
                    next_href: body.next_href,
                    total_results: None,
                })
            }
            SearchFilter::All => {
                let results: SearchResults =
                    resp.json().await.context("Parsing mixed search JSON")?;
                Ok(results)
            }
        }
    }

    pub async fn search_tracks(&self, query: &str, limit: usize) -> Result<Vec<Track>> {
        let res = self.search(query, SearchFilter::Tracks, limit).await?;
        let mut tracks = Vec::new();
        for item in res.collection {
            if let SearchResultItem::Track(t) = item {
                tracks.push(t);
            }
        }
        Ok(tracks)
    }

    /// Fetches a single track's full metadata
    pub async fn get_track(&self, track_id: u64) -> Result<Track> {
        let resp = self
            .get_public_api(&format!("tracks/{}", track_id), true)
            .await
            .context("Fetching track metadata")?;
        if !resp.status().is_success() {
            bail!("Failed to get track {}: HTTP {}", track_id, resp.status());
        }
        let track = resp.json::<Track>().await.context("Parsing track JSON")?;
        Ok(track)
    }

    /// Fetches multiple tracks in bulk by IDs
    pub async fn get_tracks_bulk(&self, track_ids: &[u64]) -> Result<Vec<Track>> {
        if track_ids.is_empty() {
            return Ok(Vec::new());
        }

        let mut all_tracks = Vec::new();
        for chunk in track_ids.chunks(45) {
            let ids_param = chunk
                .iter()
                .map(|id| id.to_string())
                .collect::<Vec<_>>()
                .join(",");
            if let Ok(resp) = self
                .get_public_api(&format!("tracks?ids={}", ids_param), true)
                .await
                && resp.status().is_success()
                && let Ok(tracks) = resp.json::<Vec<Track>>().await
            {
                all_tracks.extend(tracks);
            }
        }
        Ok(all_tracks)
    }

    /// Fetches complete playlist detail and hydrates all stub tracks
    pub async fn get_playlist_details(&self, playlist_id: u64) -> Result<Playlist> {
        let resp = self
            .get_public_api(&format!("playlists/{}", playlist_id), true)
            .await
            .context("Fetching playlist detail")?;
        if !resp.status().is_success() {
            bail!(
                "Failed to get playlist {}: HTTP {}",
                playlist_id,
                resp.status()
            );
        }
        let mut playlist: Playlist = resp.json().await.context("Parsing playlist JSON")?;

        // Identify stub tracks that lack media transcodings
        let stub_ids: Vec<u64> = playlist
            .tracks
            .iter()
            .filter(|t| {
                t.media
                    .as_ref()
                    .map(|m| m.transcodings.is_empty())
                    .unwrap_or(true)
            })
            .map(|t| t.id)
            .collect();

        if !stub_ids.is_empty()
            && let Ok(hydrated_tracks) = self.get_tracks_bulk(&stub_ids).await
        {
            use std::collections::HashMap;
            let map: HashMap<u64, Track> = hydrated_tracks.into_iter().map(|t| (t.id, t)).collect();
            for t in &mut playlist.tracks {
                if let Some(hydrated) = map.get(&t.id) {
                    *t = hydrated.clone();
                }
            }
        }

        Ok(playlist)
    }

    /// Resolves playable stream URL for a track, auto-hydrating stale/stub metadata and healing client_id if needed
    pub async fn get_stream_url(&self, track: &Track) -> Result<String> {
        let client_id = self.ensure_valid_client_id().await?;
        let oauth_token = self.session.get_oauth_token().await;

        let needs_hydration = track
            .media
            .as_ref()
            .map(|m| m.transcodings.is_empty())
            .unwrap_or(true);
        let mut full_track = if needs_hydration {
            info!(
                "Track {} is a stub or missing media transcodings, fetching full metadata...",
                track.id
            );
            self.get_track(track.id)
                .await
                .unwrap_or_else(|_| track.clone())
        } else {
            track.clone()
        };

        if let Ok(url) =
            resolve_stream_url(&self.http, &full_track, &client_id, oauth_token.as_deref()).await
        {
            return Ok(url);
        }

        // If cached track transcodings failed (e.g. stale URLs or missing track_authorization), fetch fresh metadata
        if !needs_hydration {
            info!(
                "Cached transcodings failed for track {}; re-fetching fresh track metadata...",
                track.id
            );
            if let Ok(fresh) = self.get_track(track.id).await {
                full_track = fresh;
                let current_cid = self.ensure_valid_client_id().await?;
                if let Ok(url) = resolve_stream_url(
                    &self.http,
                    &full_track,
                    &current_cid,
                    oauth_token.as_deref(),
                )
                .await
                {
                    return Ok(url);
                }
            }
        }

        // Final fallback: dynamically refresh client_id and resolve unauthenticated
        info!(
            "Refreshing client_id to recover stream resolution for track {}...",
            track.id
        );
        let fresh_cid = self.session.discover_client_id(&self.http).await?;
        resolve_stream_url(&self.http, &full_track, &fresh_cid, None).await
    }

    /// Fetches waveform point samples
    pub async fn get_waveform_samples(&self, track: &Track) -> Option<Vec<f32>> {
        fetch_waveform_samples(&self.http, track.waveform_url.as_deref()?).await
    }

    /// Resolves a track's stream and saves it as `<dest_stem>.<ext>`
    pub async fn download_track(
        &self,
        track: &Track,
        dest_stem: &std::path::Path,
    ) -> Result<crate::api::download::DownloadedFile> {
        let stream_url = self.get_stream_url(track).await?;
        crate::api::download::download_stream(&self.http, &stream_url, dest_stem).await
    }

    /// Fetches comments for a track
    pub async fn get_comments(&self, track_id: u64, limit: usize) -> Result<Vec<Comment>> {
        let resp = self
            .get_public_api(
                &format!(
                    "tracks/{}/comments?limit={}&offset=0&threaded=0&filter_replies=0",
                    track_id, limit
                ),
                false,
            )
            .await
            .context("Fetching track comments")?;
        if !resp.status().is_success() {
            bail!("Failed to get comments: HTTP {}", resp.status());
        }

        #[derive(serde::Deserialize)]
        struct CommentResp {
            #[serde(default, deserialize_with = "crate::models::lenient_vec")]
            collection: Vec<Comment>,
        }

        let body: CommentResp = resp.json().await.context("Parsing comments JSON")?;
        let mut comments = body.collection;
        comments.sort_by_key(|c| c.timestamp.unwrap_or(0));
        Ok(comments)
    }

    /// Submits a timestamped comment to a track
    pub async fn post_comment(
        &self,
        track_id: u64,
        body: &str,
        timestamp_ms: u64,
    ) -> Result<Comment> {
        let client_id = self.ensure_valid_client_id().await?;
        let oauth_token = self.session.get_oauth_token().await;

        let url = format!(
            "{}/tracks/{}/comments?client_id={}",
            API_V2_BASE, track_id, client_id
        );

        #[derive(serde::Serialize)]
        struct PostCommentPayload<'a> {
            body: &'a str,
            timestamp: u64,
        }

        let mut req = self.http.post(&url).json(&PostCommentPayload {
            body,
            timestamp: timestamp_ms,
        });

        if let Some(token) = oauth_token {
            req = req.header("Authorization", format!("OAuth {}", token));
        }

        let resp = req.send().await.context("Posting comment")?;
        if !resp.status().is_success() {
            bail!("Post comment failed with HTTP status: {}", resp.status());
        }

        let comment = resp
            .json::<Comment>()
            .await
            .context("Parsing posted comment")?;
        info!("Posted timestamped comment to track {}", track_id);
        Ok(comment)
    }

    /// Toggles like status for a track using the official SoundCloud API v2 `track_likes` endpoint
    pub async fn toggle_like(&self, track_id: u64, is_liked: bool) -> Result<()> {
        let client_id = self.ensure_valid_client_id().await?;
        let oauth_token = self
            .session
            .get_oauth_token()
            .await
            .context("Authentication required to sync track likes to SoundCloud")?;

        let user_id = match *self.session.user_id.read().await {
            Some(id) => id,
            None => {
                let me = self.get_current_user().await?;
                me.id
            }
        };

        let url = format!(
            "{}/users/{}/track_likes/{}?client_id={}",
            API_V2_BASE, user_id, track_id, client_id
        );
        let req = if is_liked {
            self.http.put(&url)
        } else {
            self.http.delete(&url)
        }
        .header("Authorization", format!("OAuth {}", oauth_token));

        let resp = req.send().await.context("Toggling track like status")?;
        if !resp.status().is_success() {
            let status = resp.status();
            let body = resp.text().await.unwrap_or_default();
            warn!(
                "SoundCloud remote track_likes returned {}: {}",
                status, body
            );
            if status.as_u16() == 403 && body.contains("captcha-delivery.com") {
                bail!("SoundCloud blocked track like with a DataDome anti-bot CAPTCHA (HTTP 403)");
            }
            bail!("SoundCloud track_likes failed with HTTP {}", status);
        }
        info!(
            "Synced track {} like status={} to SoundCloud",
            track_id, is_liked
        );
        Ok(())
    }

    /// Toggles like/save status for a playlist
    pub async fn toggle_like_playlist(&self, playlist_id: u64, is_liked: bool) -> Result<()> {
        let client_id = self.ensure_valid_client_id().await?;
        let oauth_token = self
            .session
            .get_oauth_token()
            .await
            .context("Authentication required to sync playlist likes")?;

        let user_id = match *self.session.user_id.read().await {
            Some(id) => id,
            None => {
                let me = self.get_current_user().await?;
                me.id
            }
        };

        let url = format!(
            "{}/users/{}/playlist_likes/{}?client_id={}",
            API_V2_BASE, user_id, playlist_id, client_id
        );
        let req = if is_liked {
            self.http.put(&url)
        } else {
            self.http.delete(&url)
        }
        .header("Authorization", format!("OAuth {}", oauth_token));

        let resp = req.send().await.context("Toggling playlist like status")?;
        if !resp.status().is_success() {
            let status = resp.status();
            let body = resp.text().await.unwrap_or_default();
            warn!(
                "SoundCloud remote playlist like endpoint returned {}: {}",
                status, body
            );
            if status.as_u16() == 403 && body.contains("captcha-delivery.com") {
                bail!(
                    "SoundCloud blocked playlist like with a DataDome anti-bot CAPTCHA (HTTP 403)"
                );
            }
            bail!("Failed to update playlist like status: HTTP {}", status);
        }
        info!(
            "Successfully updated playlist {} like status to {}",
            playlist_id, is_liked
        );
        Ok(())
    }

    /// Deletes a playlist owned by the authenticated user
    pub async fn delete_playlist(&self, playlist_id: u64) -> Result<()> {
        let client_id = self.ensure_valid_client_id().await?;
        let oauth_token = self
            .session
            .get_oauth_token()
            .await
            .context("Authentication required to delete playlist")?;

        let url = format!(
            "{}/playlists/{}?client_id={}",
            API_V2_BASE, playlist_id, client_id
        );
        let resp = self
            .http
            .delete(&url)
            .header("Authorization", format!("OAuth {}", oauth_token))
            .send()
            .await
            .context("Deleting playlist")?;

        if !resp.status().is_success() {
            let status = resp.status();
            let body = resp.text().await.unwrap_or_default();
            warn!(
                "Failed to delete playlist {}: HTTP {} ({})",
                playlist_id, status, body
            );
            bail!("Failed to delete playlist: HTTP {}", status);
        }
        info!("Deleted playlist {} on SoundCloud", playlist_id);
        Ok(())
    }

    /// Creates a new playlist on SoundCloud (using API v2 wrapped `{"playlist": ...}` payload)
    pub async fn create_playlist(&self, payload: CreatePlaylistPayload) -> Result<Playlist> {
        let client_id = self.ensure_valid_client_id().await?;
        let oauth_token = self
            .session
            .get_oauth_token()
            .await
            .context("Authentication required to create playlist")?;

        let url = format!("{}/playlists?client_id={}", API_V2_BASE, client_id);
        let wrapped = serde_json::json!({
            "playlist": {
                "title": payload.title,
                "description": payload.description.unwrap_or_default(),
                "sharing": payload.sharing,
                "tracks": payload.tracks,
            }
        });

        let resp = self
            .http
            .post(&url)
            .header("Authorization", format!("OAuth {}", oauth_token))
            .json(&wrapped)
            .send()
            .await
            .context("Creating playlist")?;

        if !resp.status().is_success() {
            let status = resp.status();
            let body = resp.text().await.unwrap_or_default();
            warn!(
                "Failed to create playlist on SoundCloud: HTTP {} ({})",
                status, body
            );
            if status.as_u16() == 403 && body.contains("captcha-delivery.com") {
                bail!(
                    "SoundCloud blocked playlist creation with a DataDome anti-bot CAPTCHA (HTTP 403)"
                );
            }
            bail!("Failed to create playlist, HTTP status: {}", status);
        }

        let playlist = resp
            .json::<Playlist>()
            .await
            .context("Parsing created playlist JSON")?;
        info!(
            "Created playlist '{}' (ID: {}) on SoundCloud",
            playlist.title, playlist.id
        );
        Ok(playlist)
    }

    /// Replaces the track ID list of an owned playlist on SoundCloud (`PUT /playlists/{id}`)
    pub async fn update_playlist_tracks(
        &self,
        playlist_id: u64,
        track_ids: Vec<u64>,
    ) -> Result<Playlist> {
        let client_id = self.ensure_valid_client_id().await?;
        let oauth_token = self
            .session
            .get_oauth_token()
            .await
            .context("Authentication required to edit playlist tracks")?;

        let url = format!(
            "{}/playlists/{}?client_id={}",
            API_V2_BASE, playlist_id, client_id
        );
        let body = serde_json::json!({
            "playlist": {
                "tracks": track_ids,
            }
        });

        let resp = self
            .http
            .put(&url)
            .header("Authorization", format!("OAuth {}", oauth_token))
            .json(&body)
            .send()
            .await
            .context("Updating playlist tracks")?;

        if !resp.status().is_success() {
            let status = resp.status();
            let err_body = resp.text().await.unwrap_or_default();
            warn!(
                "Failed to update playlist {} tracks: HTTP {} ({})",
                playlist_id, status, err_body
            );
            if status.as_u16() == 403 && err_body.contains("captcha-delivery.com") {
                bail!(
                    "SoundCloud blocked playlist editing with a DataDome anti-bot CAPTCHA (HTTP 403)"
                );
            }
            bail!("Failed to update playlist tracks: HTTP {}", status);
        }

        let updated = resp
            .json::<Playlist>()
            .await
            .context("Parsing updated playlist JSON")?;
        info!(
            "Synced playlist {} ({} tracks) to SoundCloud",
            playlist_id,
            updated.tracks.len()
        );
        Ok(updated)
    }

    /// Saves a new order for an owned playlist. Refuses when its tracks changed elsewhere, since
    /// writing the old list back would undo that.
    pub async fn reorder_playlist(&self, playlist_id: u64, track_ids: Vec<u64>) -> Result<()> {
        let resp = self
            .get_public_api(&format!("playlists/{playlist_id}"), true)
            .await
            .context("Checking the playlist before reordering")?;
        if !resp.status().is_success() {
            bail!(
                "Failed to get playlist {playlist_id}: HTTP {}",
                resp.status()
            );
        }
        let current: Playlist = resp.json().await.context("Parsing playlist JSON")?;
        if !same_tracks(current.tracks.iter().map(|t| t.id), &track_ids) {
            bail!("The playlist was changed somewhere else");
        }
        self.update_playlist_tracks(playlist_id, track_ids).await?;
        Ok(())
    }

    /// Appends a track to an owned playlist on SoundCloud (preserving all existing tracks)
    pub async fn add_track_to_playlist(&self, playlist_id: u64, track_id: u64) -> Result<Playlist> {
        let current = self.get_playlist_details(playlist_id).await?;
        let mut ids: Vec<u64> = current.tracks.iter().map(|t| t.id).collect();
        if !ids.contains(&track_id) {
            ids.push(track_id);
        }
        self.update_playlist_tracks(playlist_id, ids).await
    }

    /// Removes a track from an owned playlist on SoundCloud
    pub async fn remove_track_from_playlist(
        &self,
        playlist_id: u64,
        track_id: u64,
    ) -> Result<Playlist> {
        let current = self.get_playlist_details(playlist_id).await?;
        let ids: Vec<u64> = current
            .tracks
            .iter()
            .map(|t| t.id)
            .filter(|&id| id != track_id)
            .collect();
        self.update_playlist_tracks(playlist_id, ids).await
    }

    /// Uploads a new track with progress callback
    pub async fn upload_track(
        &self,
        metadata: TrackUploadMetadata,
        on_progress: impl Fn(UploadProgress) + Send + 'static,
    ) -> Result<u64> {
        let client_id = self.ensure_valid_client_id().await?;
        let oauth_token = self.session.get_oauth_token().await;
        upload_track(
            &self.upload_http,
            &client_id,
            oauth_token.as_deref(),
            metadata,
            on_progress,
        )
        .await
    }

    /// Validates a candidate OAuth token against `GET /me` without persisting it first.
    pub async fn validate_oauth_token(&self, candidate_token: &str) -> Result<UserProfile> {
        let clean = crate::api::auth::sanitize_token(candidate_token);
        if clean.is_empty() || crate::api::auth::is_jwt_expired(&clean) {
            bail!("Candidate OAuth token is empty or expired");
        }
        let client_id = self.ensure_valid_client_id().await?;
        let url = format!("{}/me?client_id={}", API_V2_BASE, client_id);
        let resp = self
            .http
            .get(&url)
            .header("Authorization", format!("OAuth {}", clean))
            .send()
            .await
            .context("Validating candidate SoundCloud OAuth token")?;

        if !resp.status().is_success() {
            bail!("Candidate OAuth token rejected: HTTP {}", resp.status());
        }

        let user: UserProfile = resp
            .json()
            .await
            .context("Parsing validated user profile JSON")?;
        Ok(user)
    }

    /// Fetches the authenticated user's profile (`GET /me`)
    pub async fn get_current_user(&self) -> Result<UserProfile> {
        let client_id = self.ensure_valid_client_id().await?;
        let oauth_token = self
            .session
            .get_oauth_token()
            .await
            .context("No active OAuth session token found. Please log in first.")?;

        let url = format!("{}/me?client_id={}", API_V2_BASE, client_id);
        let resp = self
            .http
            .get(&url)
            .header("Authorization", format!("OAuth {}", oauth_token))
            .send()
            .await
            .context("Querying SoundCloud /me endpoint")?;

        if !resp.status().is_success() {
            bail!("Failed to authenticate session: HTTP {}", resp.status());
        }

        let user: UserProfile = resp.json().await.context("Parsing user profile JSON")?;
        *self.session.user_id.write().await = Some(user.id);
        info!(
            "Authenticated SoundCloud session for user: {} (ID: {})",
            user.username, user.id
        );
        Ok(user)
    }

    /// Fetches the authenticated user's liked tracks with full pagination up to `limit`
    pub async fn get_my_liked_tracks(&self, limit: usize) -> Result<Synced<Track>> {
        let client_id = self.ensure_valid_client_id().await?;
        let oauth_token = self
            .session
            .get_oauth_token()
            .await
            .context("No active OAuth session token found")?;

        let user_id = match *self.session.user_id.read().await {
            Some(id) => id,
            None => {
                let me = self.get_current_user().await?;
                me.id
            }
        };

        #[derive(serde::Deserialize)]
        struct LikeItem {
            track: Option<Track>,
        }

        #[derive(serde::Deserialize)]
        struct LikesResp {
            #[serde(default, deserialize_with = "crate::models::lenient_vec")]
            collection: Vec<LikeItem>,
            next_href: Option<String>,
        }

        let page_size = limit.min(50);
        let mut next_url = Some(format!(
            "{}/users/{}/track_likes?client_id={}&limit={}",
            API_V2_BASE, user_id, client_id, page_size
        ));

        let mut tracks = Vec::new();
        let mut seen_ids = std::collections::HashSet::new();
        let mut pages = 0usize;

        let mut complete = true;
        while let Some(mut url) = next_url.take() {
            if tracks.len() >= limit || pages >= 8 {
                complete = false;
                break;
            }
            pages += 1;
            if !url.contains("client_id=") {
                let sep = if url.contains('?') { '&' } else { '?' };
                url.push_str(&format!("{}client_id={}", sep, client_id));
            }

            let body: LikesResp = match self.get_authed_json(&url, &oauth_token).await {
                Ok(body) => body,
                Err(e) if tracks.is_empty() => return Err(e).context("Fetching liked tracks"),
                Err(e) => {
                    warn!("Liked tracks pagination stopped early: {:#}", e);
                    complete = false;
                    break;
                }
            };
            if body.collection.is_empty() {
                break;
            }
            for item in body.collection {
                if let Some(mut track) = item.track
                    && seen_ids.insert(track.id)
                {
                    if tracks.len() >= limit {
                        complete = false;
                        break;
                    }
                    track.user_favorite = Some(true);
                    tracks.push(track);
                }
            }
            next_url = body.next_href;
        }
        Ok(Synced {
            items: tracks,
            complete,
        })
    }

    /// Authenticated GET returning parsed JSON; any non-success status is an error.
    async fn get_authed_json<T: serde::de::DeserializeOwned>(
        &self,
        url: &str,
        oauth_token: &str,
    ) -> Result<T> {
        let resp = self
            .http
            .get(url)
            .header("Authorization", format!("OAuth {}", oauth_token))
            .header("Accept-Language", "ar,en-US;q=0.8,en;q=0.5")
            .send()
            .await
            .context("Could not reach SoundCloud")?;
        if !resp.status().is_success() {
            bail!("SoundCloud returned HTTP {}", resp.status());
        }
        resp.json().await.context("Unexpected SoundCloud response")
    }

    /// Fetches the authenticated user's real personalized activity stream (`GET /stream`)
    pub async fn get_my_stream(&self, limit: usize) -> Result<Vec<Track>> {
        let client_id = self.ensure_valid_client_id().await?;
        let oauth_token = self
            .session
            .get_oauth_token()
            .await
            .context("No active OAuth session token found")?;

        let url = format!(
            "{}/stream?client_id={}&limit={}",
            API_V2_BASE, client_id, limit
        );
        let resp = self
            .http
            .get(&url)
            .header("Authorization", format!("OAuth {}", oauth_token))
            .header("Accept-Language", "ar,en-US;q=0.8,en;q=0.5")
            .send()
            .await
            .context("Fetching personalized stream")?;

        if !resp.status().is_success() {
            bail!("Failed to fetch stream: HTTP {}", resp.status());
        }

        #[derive(serde::Deserialize)]
        struct StreamItem {
            track: Option<Track>,
            playlist: Option<Playlist>,
        }

        #[derive(serde::Deserialize)]
        struct StreamResp {
            #[serde(default, deserialize_with = "crate::models::lenient_vec")]
            collection: Vec<StreamItem>,
        }

        let body: StreamResp = resp.json().await.context("Parsing stream JSON")?;
        let mut tracks = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for item in body.collection {
            if let Some(t) = item.track {
                if seen.insert(t.id) {
                    tracks.push(t);
                }
            } else if let Some(pl) = item.playlist {
                for t in pl.tracks.into_iter().take(3) {
                    if t.media
                        .as_ref()
                        .map(|m| !m.transcodings.is_empty())
                        .unwrap_or(false)
                        && seen.insert(t.id)
                    {
                        tracks.push(t);
                    }
                }
            }
        }
        Ok(tracks)
    }

    /// Fetches both created and liked/saved playlists for the authenticated user (with pagination)
    pub async fn get_my_playlists(&self, limit: usize) -> Result<Synced<Playlist>> {
        let client_id = self.ensure_valid_client_id().await?;
        let oauth_token = self
            .session
            .get_oauth_token()
            .await
            .context("No active OAuth session token found")?;

        let user_id = match *self.session.user_id.read().await {
            Some(id) => id,
            None => {
                let me = self.get_current_user().await?;
                me.id
            }
        };

        #[derive(serde::Deserialize)]
        struct Page {
            #[serde(default)]
            collection: Vec<serde_json::Value>,
            next_href: Option<String>,
        }

        let mut playlists: Vec<Playlist> = Vec::new();
        let mut seen_ids = std::collections::HashSet::new();
        let mut complete = true;
        let mut last_err = None;
        let page_size = limit.min(50);

        // Created playlists first, then liked/saved ones (whose items wrap the playlist)
        for endpoint in ["playlists", "playlist_likes"] {
            let mut next_url = Some(format!(
                "{}/users/{}/{}?client_id={}&limit={}",
                API_V2_BASE, user_id, endpoint, client_id, page_size
            ));
            let mut pages = 0usize;
            while let Some(mut url) = next_url.take() {
                if playlists.len() >= limit || pages >= 5 {
                    complete = false;
                    break;
                }
                pages += 1;
                if !url.contains("client_id=") {
                    let sep = if url.contains('?') { '&' } else { '?' };
                    url.push_str(&format!("{}client_id={}", sep, client_id));
                }
                let page: Page = match self.get_authed_json(&url, &oauth_token).await {
                    Ok(page) => page,
                    Err(e) => {
                        warn!("Fetching {} failed: {:#}", endpoint, e);
                        complete = false;
                        last_err = Some(e);
                        break;
                    }
                };
                if page.collection.is_empty() {
                    break;
                }
                for mut item in page.collection {
                    if endpoint == "playlist_likes" {
                        item = item
                            .get_mut("playlist")
                            .map(serde_json::Value::take)
                            .unwrap_or_default();
                    }
                    if let Ok(pl) = serde_json::from_value::<Playlist>(item)
                        && seen_ids.insert(pl.id)
                    {
                        playlists.push(pl);
                    }
                }
                next_url = page.next_href;
            }
        }

        // "Nothing could be fetched" must never look like "the user has no playlists"
        if playlists.is_empty()
            && let Some(e) = last_err
        {
            return Err(e).context("Fetching playlists");
        }

        info!(
            "Fetched {} playlists (complete: {})",
            playlists.len(),
            complete
        );
        Ok(Synced {
            items: playlists,
            complete,
        })
    }

    /// Fetches recent user activities / notifications
    pub async fn get_activities(
        &self,
        limit: usize,
    ) -> Result<Vec<crate::models::activity::ActivityItem>> {
        let client_id = self.ensure_valid_client_id().await?;
        let oauth_token = self
            .session
            .get_oauth_token()
            .await
            .context("Authentication required to view notifications")?;

        let url = format!(
            "{}/activities?client_id={}&limit={}",
            API_V2_BASE, client_id, limit
        );
        let resp = self
            .http
            .get(&url)
            .header("Authorization", format!("OAuth {}", oauth_token))
            .header("Accept-Language", "ar,en-US;q=0.8,en;q=0.5")
            .send()
            .await
            .context("Fetching activities")?;

        if !resp.status().is_success() {
            bail!("Activities request returned HTTP {}", resp.status());
        }

        let body: crate::models::activity::ActivitiesResponse =
            resp.json().await.context("Parsing activities JSON")?;
        Ok(body.collection)
    }

    /// Fetches user conversation threads
    pub async fn get_conversations(
        &self,
        limit: usize,
    ) -> Result<Vec<crate::models::conversation::Conversation>> {
        let client_id = self.ensure_valid_client_id().await?;
        let oauth_token = self
            .session
            .get_oauth_token()
            .await
            .context("Authentication required to view conversations")?;

        let user_id = match *self.session.user_id.read().await {
            Some(id) => id,
            None => {
                let user = self.get_current_user().await?;
                user.id
            }
        };

        let url = format!(
            "{}/users/{}/conversations?client_id={}&limit={}",
            API_V2_BASE, user_id, client_id, limit
        );
        let resp = self
            .http
            .get(&url)
            .header("Authorization", format!("OAuth {}", oauth_token))
            .header("Accept-Language", "ar,en-US;q=0.8,en;q=0.5")
            .send()
            .await
            .context("Fetching conversations")?;

        if !resp.status().is_success() {
            bail!("Conversations request returned HTTP {}", resp.status());
        }

        let body: crate::models::conversation::ConversationsResponse =
            resp.json().await.context("Parsing conversations JSON")?;
        Ok(body.collection)
    }

    /// Fetches messages in a conversation thread with another user
    pub async fn get_conversation_messages(
        &self,
        other_user_id: u64,
        limit: usize,
    ) -> Result<Vec<crate::models::conversation::ConversationMessage>> {
        let client_id = self.ensure_valid_client_id().await?;
        let oauth_token = self
            .session
            .get_oauth_token()
            .await
            .context("Authentication required to view messages")?;

        let user_id = match *self.session.user_id.read().await {
            Some(id) => id,
            None => {
                let user = self.get_current_user().await?;
                user.id
            }
        };

        let url = format!(
            "{}/users/{}/conversations/{}/messages?client_id={}&limit={}",
            API_V2_BASE, user_id, other_user_id, client_id, limit
        );
        let resp = self
            .http
            .get(&url)
            .header("Authorization", format!("OAuth {}", oauth_token))
            .header("Accept-Language", "ar,en-US;q=0.8,en;q=0.5")
            .send()
            .await
            .context("Fetching conversation messages")?;

        if !resp.status().is_success() {
            bail!("Messages request returned HTTP {}", resp.status());
        }

        let body: crate::models::conversation::ConversationMessagesResponse =
            resp.json().await.context("Parsing messages JSON")?;
        Ok(body.collection)
    }

    /// Sends a direct message to another user in a conversation thread
    pub async fn send_conversation_message(
        &self,
        other_user_id: u64,
        content: &str,
    ) -> Result<crate::models::conversation::ConversationMessage> {
        let client_id = self.ensure_valid_client_id().await?;
        let oauth_token = self
            .session
            .get_oauth_token()
            .await
            .context("Authentication required to send message")?;

        let user_id = match *self.session.user_id.read().await {
            Some(id) => id,
            None => {
                let user = self.get_current_user().await?;
                user.id
            }
        };

        let url = format!(
            "{}/users/{}/conversations/{}/messages?client_id={}",
            API_V2_BASE, user_id, other_user_id, client_id
        );
        let resp = self
            .http
            .post(&url)
            .header("Authorization", format!("OAuth {}", oauth_token))
            .header("Accept-Language", "ar,en-US;q=0.8,en;q=0.5")
            .json(&serde_json::json!({ "content": content }))
            .send()
            .await
            .context("Sending message")?;

        if !resp.status().is_success() {
            let status = resp.status();
            let err = resp.text().await.unwrap_or_default();
            bail!("Failed to send message (HTTP {}): {}", status, err);
        }

        let msg: crate::models::conversation::ConversationMessage =
            resp.json().await.context("Parsing sent message JSON")?;
        Ok(msg)
    }

    /// Updates authenticated user profile information
    pub async fn update_profile(
        &self,
        username: &str,
        bio: Option<&str>,
        city: Option<&str>,
        country_code: Option<&str>,
    ) -> Result<UserProfile> {
        let client_id = self.ensure_valid_client_id().await?;
        let oauth_token = self
            .session
            .get_oauth_token()
            .await
            .context("Authentication required to update profile")?;

        let url = format!("{}/me?client_id={}", API_V2_BASE, client_id);
        let mut user_payload = serde_json::json!({
            "username": username,
        });

        if let Some(b) = bio {
            user_payload["description"] = serde_json::Value::String(b.to_string());
        }
        if let Some(c) = city {
            user_payload["city"] = serde_json::Value::String(c.to_string());
        }
        if let Some(cc) = country_code {
            user_payload["country_code"] = serde_json::Value::String(cc.to_string());
        }

        let resp = self
            .http
            .put(&url)
            .header("Authorization", format!("OAuth {}", oauth_token))
            .header(
                "User-Agent",
                "Mozilla/5.0 (X11; Linux x86_64; rv:130.0) Gecko/20100101 Firefox/130.0",
            )
            .json(&serde_json::json!({ "user": user_payload }))
            .send()
            .await
            .context("Sending profile update")?;

        if !resp.status().is_success() {
            let status = resp.status();
            let err = resp.text().await.unwrap_or_default();
            bail!("Profile update failed (HTTP {}): {}", status, err);
        }

        // Return updated user profile
        self.get_current_user().await
    }

    /// Uploads an avatar image for the authenticated user
    pub async fn upload_avatar(&self, image_path: &str) -> Result<()> {
        let client_id = self.ensure_valid_client_id().await?;
        let oauth_token = self
            .session
            .get_oauth_token()
            .await
            .context("Authentication required to upload avatar")?;

        let url = format!("{}/me/profile/avatar?client_id={}", API_V2_BASE, client_id);

        let file = tokio::fs::File::open(image_path).await?;
        let filename = std::path::Path::new(image_path)
            .file_name()
            .map(|f| f.to_string_lossy().to_string())
            .unwrap_or_else(|| "avatar.jpg".to_string());

        let stream = tokio_util::codec::FramedRead::new(file, tokio_util::codec::BytesCodec::new());
        let part = reqwest::multipart::Part::stream(reqwest::Body::wrap_stream(stream))
            .file_name(filename)
            .mime_str("image/jpeg")?;

        let form = reqwest::multipart::Form::new().part("image_data", part);

        let resp = self
            .upload_http
            .post(&url)
            .header("Authorization", format!("OAuth {}", oauth_token))
            .header(
                "User-Agent",
                "Mozilla/5.0 (X11; Linux x86_64; rv:130.0) Gecko/20100101 Firefox/130.0",
            )
            .multipart(form)
            .send()
            .await
            .context("Uploading avatar image")?;

        if !resp.status().is_success() {
            let status = resp.status();
            let err = resp.text().await.unwrap_or_default();
            bail!("Avatar upload failed (HTTP {}): {}", status, err);
        }

        Ok(())
    }

    /// Fetches public profile details for any artist / user by ID
    pub async fn get_user_profile(&self, user_id: u64) -> Result<UserProfile> {
        let resp = self
            .get_public_api(&format!("users/{}", user_id), true)
            .await
            .context("Fetching user profile")?;
        if !resp.status().is_success() {
            bail!(
                "Failed to get user profile {}: HTTP {}",
                user_id,
                resp.status()
            );
        }
        let user = resp
            .json::<UserProfile>()
            .await
            .context("Parsing user JSON")?;
        Ok(user)
    }

    /// Fetches an artist's tracks
    pub async fn get_user_tracks(&self, user_id: u64, limit: usize) -> Result<Vec<Track>> {
        let resp = self
            .get_public_api(&format!("users/{}/tracks?limit={}", user_id, limit), true)
            .await
            .context("Fetching user tracks")?;
        if !resp.status().is_success() {
            bail!("Failed to get user tracks: HTTP {}", resp.status());
        }
        #[derive(serde::Deserialize)]
        struct UserTracksResp {
            #[serde(default, deserialize_with = "crate::models::lenient_vec")]
            collection: Vec<Track>,
        }
        let body: UserTracksResp = resp.json().await.context("Parsing user tracks JSON")?;
        Ok(body.collection)
    }

    /// One page of everything an artist uploaded, newest first, and where the next page is.
    /// `next` is the value returned with the previous page.
    pub async fn get_user_tracks_page(
        &self,
        user_id: u64,
        next: Option<&str>,
    ) -> Result<(Vec<Track>, Option<String>)> {
        let first = format!("users/{user_id}/tracks?limit=40&linked_partitioning=1");
        let resp = self
            .get_public_api(relative_path(next.unwrap_or(&first)), true)
            .await
            .context("Fetching more of an artist's tracks")?;
        if !resp.status().is_success() {
            bail!("Failed to get user tracks: HTTP {}", resp.status());
        }
        let page: TrackPage = resp.json().await.context("Parsing user tracks JSON")?;
        Ok((page.collection, page.next_href))
    }

    /// Tracks SoundCloud considers similar.
    pub async fn get_related_tracks(&self, track_id: u64, limit: usize) -> Result<Vec<Track>> {
        let resp = self
            .get_public_api(&format!("tracks/{track_id}/related?limit={limit}"), true)
            .await
            .context("Fetching similar tracks")?;
        if !resp.status().is_success() {
            bail!("Failed to get similar tracks: HTTP {}", resp.status());
        }
        let page: TrackPage = resp.json().await.context("Parsing similar tracks JSON")?;
        Ok(page.collection)
    }

    /// Fetches top tracks or falls back to recent tracks
    pub async fn get_user_top_tracks(&self, user_id: u64, limit: usize) -> Result<Vec<Track>> {
        if let Ok(resp) = self
            .get_public_api(
                &format!("users/{}/toptracks?limit={}", user_id, limit),
                true,
            )
            .await
            && resp.status().is_success()
        {
            #[derive(serde::Deserialize)]
            struct UserTracksResp {
                #[serde(default, deserialize_with = "crate::models::lenient_vec")]
                collection: Vec<Track>,
            }
            if let Ok(body) = resp.json::<UserTracksResp>().await
                && !body.collection.is_empty()
            {
                return Ok(body.collection);
            }
        }
        // Fallback to general tracks
        self.get_user_tracks(user_id, limit).await
    }

    /// Checks if current authenticated user follows this artist
    pub async fn is_following_user(&self, user_id: u64) -> bool {
        if let Ok(client_id) = self.ensure_valid_client_id().await
            && let Some(token) = self.session.get_oauth_token().await
        {
            let url = format!(
                "{}/me/followings/{}?client_id={}",
                API_V2_BASE, user_id, client_id
            );
            if let Ok(resp) = self
                .http
                .get(&url)
                .header("Authorization", format!("OAuth {}", token))
                .send()
                .await
            {
                return resp.status().is_success();
            }
        }
        false
    }

    /// Follow or unfollow an artist
    pub async fn follow_user(&self, user_id: u64, follow: bool) -> Result<()> {
        let client_id = self.ensure_valid_client_id().await?;
        let token = self
            .session
            .get_oauth_token()
            .await
            .context("Authentication required to follow")?;
        let url = format!(
            "{}/me/followings/{}?client_id={}",
            API_V2_BASE, user_id, client_id
        );
        let req = if follow {
            self.http.put(&url)
        } else {
            self.http.delete(&url)
        };
        let resp = req
            .header("Authorization", format!("OAuth {}", token))
            .send()
            .await?;
        if !resp.status().is_success() {
            bail!("SoundCloud returned HTTP {}", resp.status());
        }
        Ok(())
    }

    /// Resolves any SoundCloud web or shortlink URL (`soundcloud.com/...`, `m.soundcloud.com/...`, `on.soundcloud.com/...`, `soundcloud://...`)
    pub async fn resolve_url(&self, raw_url: &str) -> Result<ResolvedSoundCloudUrl> {
        let mut normalized = raw_url.trim().to_string();
        if let Some(rest) = normalized.strip_prefix("soundcloud://") {
            let path = rest.trim_start_matches('/');
            // Direct numeric ID URIs: soundcloud://tracks/123, soundcloud://playlists/123, soundcloud://users/123
            let parts: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
            if parts.len() == 2
                && let Ok(id) = parts[1].parse::<u64>()
            {
                match parts[0] {
                    "tracks" | "track" => {
                        return Ok(ResolvedSoundCloudUrl::Track(self.get_track(id).await?));
                    }
                    "playlists" | "playlist" | "sets" => {
                        return Ok(ResolvedSoundCloudUrl::Playlist(
                            self.get_playlist_details(id).await?,
                        ));
                    }
                    "users" | "user" => {
                        return Ok(ResolvedSoundCloudUrl::User(
                            self.get_user_profile(id).await?,
                        ));
                    }
                    _ => {}
                }
            }
            normalized = if path.starts_with("http") {
                path.to_string()
            } else {
                format!("https://soundcloud.com/{}", path)
            };
        }

        // Expand on.soundcloud.com shortlinks by following HTTP redirects
        if let Ok(parsed) = url::Url::parse(&normalized)
            && parsed
                .host_str()
                .map(|h| h.eq_ignore_ascii_case("on.soundcloud.com"))
                .unwrap_or(false)
            && let Ok(resp) = self.http.get(&normalized).send().await
        {
            normalized = resp.url().to_string();
        }

        // Normalize scheme & host (m.soundcloud.com / www.soundcloud.com -> soundcloud.com) because
        // SoundCloud's /resolve endpoint returns 404 for m.soundcloud.com URLs.
        if let Ok(mut parsed) = url::Url::parse(&normalized) {
            let _ = parsed.set_scheme("https");
            if let Some(host) = parsed.host_str().map(|h| h.to_ascii_lowercase())
                && (host == "m.soundcloud.com" || host == "www.soundcloud.com")
            {
                let _ = parsed.set_host(Some("soundcloud.com"));
            }
            normalized = parsed.to_string();
        }

        let encoded = urlencoding::encode(&normalized);
        let resp = self
            .get_public_api(&format!("resolve?url={}", encoded), true)
            .await
            .context("Resolving SoundCloud URL")?;

        if !resp.status().is_success() {
            bail!(
                "Failed to resolve URL '{}': HTTP {}",
                normalized,
                resp.status()
            );
        }

        let val: serde_json::Value = resp
            .json()
            .await
            .context("Parsing resolved SoundCloud JSON")?;
        let kind = val.get("kind").and_then(|k| k.as_str()).unwrap_or("");
        match kind {
            "track" => {
                let track: Track = serde_json::from_value(val).context("Parsing resolved track")?;
                Ok(ResolvedSoundCloudUrl::Track(track))
            }
            "playlist" => {
                let mut playlist: Playlist =
                    serde_json::from_value(val).context("Parsing resolved playlist")?;
                if playlist.tracks.iter().any(|t| {
                    t.media
                        .as_ref()
                        .map(|m| m.transcodings.is_empty())
                        .unwrap_or(true)
                }) && let Ok(hydrated) = self.get_playlist_details(playlist.id).await
                {
                    playlist = hydrated;
                }
                Ok(ResolvedSoundCloudUrl::Playlist(playlist))
            }
            "user" => {
                let user: UserProfile =
                    serde_json::from_value(val).context("Parsing resolved user")?;
                Ok(ResolvedSoundCloudUrl::User(user))
            }
            other => bail!(
                "Unsupported SoundCloud link kind '{}' for {}",
                other,
                normalized
            ),
        }
    }
}

#[derive(Debug, Clone)]
pub enum ResolvedSoundCloudUrl {
    Track(Track),
    Playlist(Playlist),
    User(UserProfile),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reordering_needs_the_same_tracks() {
        assert!(same_tracks([1, 2, 3].into_iter(), &[3, 1, 2]));
        assert!(!same_tracks([1, 2, 3, 4].into_iter(), &[3, 1, 2]));
        assert!(!same_tracks([1, 2, 2].into_iter(), &[1, 1, 2]));
    }

    #[test]
    fn next_pages_are_requested_from_soundcloud_only() {
        assert_eq!(
            relative_path("https://api-v2.soundcloud.com/search?q=a&offset=30"),
            "/search?q=a&offset=30"
        );
        assert_eq!(relative_path("search?q=a"), "search?q=a");
    }
}
