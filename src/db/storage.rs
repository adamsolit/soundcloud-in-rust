use anyhow::{Context, Result};
use rusqlite::{Connection, params};
use std::fs;
use std::sync::{Arc, Mutex};
use tracing::{debug, info};

use crate::models::track::Track;

/// Longest queue that is restored after a restart.
const MAX_SAVED_QUEUE: usize = 1000;

#[derive(Clone)]
pub struct Database {
    conn: Arc<Mutex<Connection>>,
}

impl Database {
    pub fn new() -> Result<Self> {
        let app_dir = crate::paths::data_dir();
        fs::create_dir_all(&app_dir)?;
        let db_path = app_dir.join("library.sqlite3");

        let conn = Connection::open(&db_path)
            .with_context(|| format!("Opening SQLite database at {:?}", db_path))?;

        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        // Enable WAL mode for high concurrency & low write latency
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;

        let db = Self {
            conn: Arc::new(Mutex::new(conn)),
        };

        db.init_schema()?;
        info!("SQLite database initialized at {:?}", db_path);
        Ok(db)
    }

    pub fn new_in_memory() -> Result<Self> {
        let conn = Connection::open_in_memory().context("Opening in-memory SQLite database")?;
        let db = Self {
            conn: Arc::new(Mutex::new(conn)),
        };
        db.init_schema()?;
        Ok(db)
    }

    fn init_schema(&self) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute_batch(
            r#"
            CREATE TABLE IF NOT EXISTS cached_tracks (
                id INTEGER PRIMARY KEY,
                title TEXT NOT NULL,
                artist TEXT NOT NULL,
                duration INTEGER NOT NULL,
                artwork_url TEXT,
                waveform_url TEXT,
                permalink_url TEXT,
                is_liked INTEGER DEFAULT 0,
                json_payload TEXT NOT NULL,
                cached_at DATETIME DEFAULT CURRENT_TIMESTAMP
            );

            CREATE TABLE IF NOT EXISTS playback_history (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                track_id INTEGER NOT NULL,
                played_at DATETIME DEFAULT CURRENT_TIMESTAMP,
                FOREIGN KEY(track_id) REFERENCES cached_tracks(id)
            );

            CREATE TABLE IF NOT EXISTS offline_playlists (
                id INTEGER PRIMARY KEY,
                title TEXT NOT NULL,
                description TEXT,
                tracks_json TEXT NOT NULL,
                synced_at DATETIME DEFAULT CURRENT_TIMESTAMP
            );

            CREATE TABLE IF NOT EXISTS waveform_cache (
                track_id INTEGER PRIMARY KEY,
                samples_blob TEXT NOT NULL,
                updated_at DATETIME DEFAULT CURRENT_TIMESTAMP
            );

            CREATE TABLE IF NOT EXISTS app_settings (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS bookmarks (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                track_id INTEGER NOT NULL,
                timestamp_ms INTEGER NOT NULL,
                note TEXT NOT NULL,
                created_at DATETIME DEFAULT CURRENT_TIMESTAMP
            );

            CREATE TABLE IF NOT EXISTS stashed_tracks (
                track_id INTEGER PRIMARY KEY,
                file_path TEXT NOT NULL,
                file_size INTEGER NOT NULL,
                json_payload TEXT NOT NULL,
                stashed_at DATETIME DEFAULT CURRENT_TIMESTAMP
            );

            CREATE TABLE IF NOT EXISTS track_positions (
                track_id INTEGER PRIMARY KEY,
                position_ms INTEGER NOT NULL,
                updated_at DATETIME DEFAULT CURRENT_TIMESTAMP
            );

            CREATE TABLE IF NOT EXISTS pending_likes (
                track_id INTEGER PRIMARY KEY,
                liked INTEGER NOT NULL
            );

            CREATE INDEX IF NOT EXISTS idx_history_played_at ON playback_history(played_at DESC);
            CREATE INDEX IF NOT EXISTS idx_cached_tracks_liked ON cached_tracks(is_liked);
            CREATE INDEX IF NOT EXISTS idx_bookmarks_track ON bookmarks(track_id);
            CREATE INDEX IF NOT EXISTS idx_stashed_tracks_at ON stashed_tracks(stashed_at DESC);
            "#,
        )?;
        Ok(())
    }

    pub fn cache_track(&self, track: &Track, is_liked: bool) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        let payload = serde_json::to_string(track)?;
        conn.execute(
            r#"
            INSERT INTO cached_tracks (id, title, artist, duration, artwork_url, waveform_url, permalink_url, is_liked, json_payload, cached_at)
            VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, CURRENT_TIMESTAMP)
            ON CONFLICT(id) DO UPDATE SET
                title = excluded.title,
                artist = excluded.artist,
                duration = excluded.duration,
                artwork_url = excluded.artwork_url,
                waveform_url = excluded.waveform_url,
                permalink_url = excluded.permalink_url,
                is_liked = CASE WHEN excluded.is_liked = 1 THEN 1 ELSE cached_tracks.is_liked END,
                json_payload = excluded.json_payload,
                -- Likes are ordered by cached_at: playing a liked track must not reorder them
                cached_at = CASE WHEN cached_tracks.is_liked = 1 THEN cached_tracks.cached_at ELSE CURRENT_TIMESTAMP END
            "#,
            params![
                track.id as i64,
                track.title,
                track.artist_name(),
                track.duration as i64,
                track.artwork_url,
                track.waveform_url,
                track.permalink_url,
                if is_liked { 1 } else { 0 },
                payload
            ],
        )?;
        debug!("Cached track {}: {}", track.id, track.title);
        Ok(())
    }

    pub fn get_liked_tracks(&self) -> Result<Vec<Track>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT json_payload FROM cached_tracks WHERE is_liked = 1 ORDER BY cached_at DESC LIMIT 250",
        )?;
        let rows = stmt.query_map([], |row| {
            let json_str: String = row.get(0)?;
            Ok(json_str)
        })?;

        let mut tracks = Vec::new();
        for row in rows {
            let json_str = row?;
            if let Ok(mut track) = serde_json::from_str::<Track>(&json_str) {
                track.user_favorite = Some(true);
                tracks.push(track);
            }
        }
        Ok(tracks)
    }

    /// Replaces the local liked-track set with SoundCloud's complete list (newest-first).
    pub fn sync_liked_tracks(&self, tracks: &[Track]) -> Result<()> {
        self.merge_liked_tracks(tracks, true)
    }

    /// Merges the newest likes from SoundCloud (newest-first) into the local set.
    ///
    /// With `complete == false`, `tracks` is only the newest part of the list: a local like is
    /// dropped only if it is newer than the oldest track received (so it *would* have been in the
    /// list), and older likes are kept. Likes that never reached SoundCloud always win.
    pub fn merge_liked_tracks(&self, tracks: &[Track], complete: bool) -> Result<()> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        tx.execute_batch(
            "CREATE TEMP TABLE IF NOT EXISTS fetched_likes (id INTEGER PRIMARY KEY);
             DELETE FROM fetched_likes;",
        )?;
        {
            let mut insert = tx.prepare("INSERT OR IGNORE INTO fetched_likes (id) VALUES (?1)")?;
            for t in tracks {
                insert.execute([t.id as i64])?;
            }
        }
        // SoundCloud already agrees with these, so they are no longer pending
        tx.execute(
            "DELETE FROM pending_likes WHERE liked = 1 AND track_id IN (SELECT id FROM fetched_likes)",
            [],
        )?;
        tx.execute(
            r#"
            UPDATE cached_tracks SET is_liked = 0
            WHERE is_liked = 1
              AND id NOT IN (SELECT id FROM fetched_likes)
              AND id NOT IN (SELECT track_id FROM pending_likes WHERE liked = 1)
              AND (?1 OR cached_at > (
                  SELECT MIN(cached_at) FROM cached_tracks
                  WHERE is_liked = 1 AND id IN (SELECT id FROM fetched_likes)
              ))
            "#,
            [complete],
        )?;

        // Assign monotonic descending timestamps so `ORDER BY cached_at DESC` preserves SoundCloud order
        let base_secs = chrono::Utc::now().timestamp();
        let total = tracks.len() as i64;
        for (idx, track) in tracks.iter().enumerate() {
            let mut t = track.clone();
            t.user_favorite = Some(true);
            let payload = serde_json::to_string(&t)?;
            let ts = chrono::DateTime::from_timestamp(base_secs - idx as i64, 0)
                .map(|dt| dt.format("%Y-%m-%d %H:%M:%S").to_string())
                .unwrap_or_else(|| format!("{:012}", total - idx as i64));
            tx.execute(
                r#"
                INSERT INTO cached_tracks (id, title, artist, duration, artwork_url, waveform_url, permalink_url, is_liked, json_payload, cached_at)
                VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 1, ?8, ?9)
                ON CONFLICT(id) DO UPDATE SET
                    title = excluded.title,
                    artist = excluded.artist,
                    duration = excluded.duration,
                    artwork_url = excluded.artwork_url,
                    waveform_url = excluded.waveform_url,
                    permalink_url = excluded.permalink_url,
                    is_liked = 1,
                    json_payload = excluded.json_payload,
                    cached_at = excluded.cached_at
                "#,
                params![
                    t.id as i64,
                    t.title,
                    t.artist_name(),
                    t.duration as i64,
                    t.artwork_url,
                    t.waveform_url,
                    t.permalink_url,
                    payload,
                    ts
                ],
            )?;
        }
        tx.execute(
            "UPDATE cached_tracks SET is_liked = 0
             WHERE id IN (SELECT track_id FROM pending_likes WHERE liked = 0)",
            [],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Remembers a like/unlike SoundCloud has not accepted, so syncs don't revert it.
    pub fn set_like_pending(&self, track_id: u64, liked: bool) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT OR REPLACE INTO pending_likes (track_id, liked) VALUES (?1, ?2)",
            params![track_id as i64, liked],
        )?;
        Ok(())
    }

    pub fn clear_like_pending(&self, track_id: u64) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "DELETE FROM pending_likes WHERE track_id = ?1",
            [track_id as i64],
        )?;
        Ok(())
    }

    /// Removes everything tied to the signed-in account. Bookmarks, history and downloads stay.
    pub fn clear_account_data(&self) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute_batch(
            "UPDATE cached_tracks SET is_liked = 0;
             DELETE FROM pending_likes;
             DELETE FROM offline_playlists;
             DELETE FROM app_settings WHERE key = 'current_user_profile';",
        )?;
        Ok(())
    }

    /// Bounds tables that otherwise grow with every play. Liked, bookmarked, downloaded and
    /// recently played tracks are never touched.
    pub fn prune(&self) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute_batch(
            r#"
            DELETE FROM playback_history WHERE id NOT IN (
                SELECT id FROM playback_history ORDER BY id DESC LIMIT 2000);
            DELETE FROM waveform_cache WHERE track_id NOT IN (
                SELECT track_id FROM waveform_cache ORDER BY updated_at DESC LIMIT 500);
            DELETE FROM track_positions WHERE track_id NOT IN (
                SELECT track_id FROM track_positions ORDER BY updated_at DESC LIMIT 500);
            DELETE FROM cached_tracks WHERE is_liked = 0
                AND id NOT IN (SELECT track_id FROM playback_history)
                AND id NOT IN (SELECT track_id FROM bookmarks)
                AND id NOT IN (SELECT track_id FROM stashed_tracks);
            "#,
        )?;
        Ok(())
    }

    /// Merges playlists without deleting cached ones that are missing from `playlists`.
    pub fn merge_playlists(&self, playlists: &[crate::models::playlist::Playlist]) -> Result<()> {
        let fetched: std::collections::HashSet<u64> = playlists.iter().map(|p| p.id).collect();
        let mut merged = playlists.to_vec();
        merged.extend(
            self.get_cached_playlists()?
                .into_iter()
                .filter(|p| !fetched.contains(&p.id)),
        );
        self.cache_playlists(&merged)
    }

    pub fn cache_playlists(&self, playlists: &[crate::models::playlist::Playlist]) -> Result<()> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        tx.execute("DELETE FROM offline_playlists", [])?;
        let base_secs = chrono::Utc::now().timestamp();
        for (idx, pl) in playlists.iter().enumerate() {
            let json = serde_json::to_string(pl)?;
            let ts = chrono::DateTime::from_timestamp(base_secs - idx as i64, 0)
                .map(|dt| dt.format("%Y-%m-%d %H:%M:%S").to_string())
                .unwrap_or_default();
            tx.execute(
                "INSERT OR REPLACE INTO offline_playlists (id, title, description, tracks_json, synced_at) VALUES (?1, ?2, ?3, ?4, ?5)",
                params![pl.id as i64, pl.title, pl.description, json, ts],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn get_cached_playlists(&self) -> Result<Vec<crate::models::playlist::Playlist>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt =
            conn.prepare("SELECT tracks_json FROM offline_playlists ORDER BY synced_at DESC")?;
        let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
        let mut playlists = Vec::new();
        for row in rows {
            if let Ok(json_str) = row
                && let Ok(pl) = serde_json::from_str::<crate::models::playlist::Playlist>(&json_str)
            {
                playlists.push(pl);
            }
        }
        Ok(playlists)
    }

    pub fn set_track_liked(&self, track_id: u64, liked: bool) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE cached_tracks SET is_liked = ?1 WHERE id = ?2",
            params![if liked { 1 } else { 0 }, track_id as i64],
        )?;
        Ok(())
    }

    pub fn is_track_liked(&self, track_id: u64) -> bool {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            "SELECT is_liked FROM cached_tracks WHERE id = ?1",
            params![track_id as i64],
            |row| row.get::<_, i64>(0),
        )
        .map(|v| v == 1)
        .unwrap_or(false)
    }

    pub fn get_liked_track_ids(&self) -> std::collections::HashSet<u64> {
        let conn = self.conn.lock().unwrap();
        let mut ids = std::collections::HashSet::new();
        if let Ok(mut stmt) = conn.prepare("SELECT id FROM cached_tracks WHERE is_liked = 1")
            && let Ok(rows) = stmt.query_map([], |row| row.get::<_, i64>(0))
        {
            for id in rows.flatten() {
                if id >= 0 {
                    ids.insert(id as u64);
                }
            }
        }
        ids
    }

    pub fn clear_cached_playlists(&self) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute("DELETE FROM offline_playlists", [])?;
        Ok(())
    }

    pub fn record_playback(&self, track_id: u64) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO playback_history (track_id, played_at) VALUES (?1, CURRENT_TIMESTAMP)",
            params![track_id as i64],
        )?;
        Ok(())
    }

    pub fn get_playback_history(&self, limit: usize) -> Result<Vec<Track>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            r#"
            SELECT c.json_payload
            FROM playback_history h
            JOIN cached_tracks c ON h.track_id = c.id
            GROUP BY h.track_id
            ORDER BY MAX(h.id) DESC
            LIMIT ?1
            "#,
        )?;
        let rows = stmt.query_map([limit as i64], |row| {
            let json_str: String = row.get(0)?;
            Ok(json_str)
        })?;

        let mut tracks = Vec::new();
        for row in rows {
            let json_str = row?;
            if let Ok(track) = serde_json::from_str::<Track>(&json_str) {
                tracks.push(track);
            }
        }
        Ok(tracks)
    }

    pub fn get_cached_waveform(&self, track_id: u64) -> Result<Option<Vec<f32>>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt =
            conn.prepare("SELECT samples_blob FROM waveform_cache WHERE track_id = ?1")?;
        let mut rows = stmt.query([track_id as i64])?;
        if let Some(row) = rows.next()? {
            let json_str: String = row.get(0)?;
            let samples: Vec<f32> = serde_json::from_str(&json_str)?;
            Ok(Some(samples))
        } else {
            Ok(None)
        }
    }

    pub fn save_cached_waveform(&self, track_id: u64, samples: &[f32]) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        let json_str = serde_json::to_string(samples)?;
        conn.execute(
            r#"
            INSERT INTO waveform_cache (track_id, samples_blob, updated_at)
            VALUES (?1, ?2, CURRENT_TIMESTAMP)
            ON CONFLICT(track_id) DO UPDATE SET
                samples_blob = excluded.samples_blob,
                updated_at = CURRENT_TIMESTAMP
            "#,
            params![track_id as i64, json_str],
        )?;
        Ok(())
    }

    pub fn get_setting(&self, key: &str) -> Result<Option<String>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare("SELECT value FROM app_settings WHERE key = ?1")?;
        let mut rows = stmt.query([key])?;
        if let Some(row) = rows.next()? {
            let val: String = row.get(0)?;
            Ok(Some(val))
        } else {
            Ok(None)
        }
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            r#"
            INSERT INTO app_settings (key, value) VALUES (?1, ?2)
            ON CONFLICT(key) DO UPDATE SET value = excluded.value
            "#,
            params![key, value],
        )?;
        Ok(())
    }

    pub fn get_bool_setting(&self, key: &str, default: bool) -> bool {
        self.get_setting(key)
            .ok()
            .flatten()
            .map(|s| s == "true" || s == "1")
            .unwrap_or(default)
    }

    pub fn set_bool_setting(&self, key: &str, val: bool) -> Result<()> {
        self.set_setting(key, if val { "true" } else { "false" })
    }

    pub fn save_user_profile(&self, user: &crate::models::user::UserProfile) -> Result<()> {
        let json = serde_json::to_string(user)?;
        self.set_setting("current_user_profile", &json)
    }

    pub fn get_user_profile(&self) -> Result<Option<crate::models::user::UserProfile>> {
        if let Some(json) = self.get_setting("current_user_profile")?
            && let Ok(profile) = serde_json::from_str(&json)
        {
            return Ok(Some(profile));
        }
        Ok(None)
    }

    pub fn save_playback_state(&self, track: &Track, position_ms: u64) -> Result<()> {
        let state = SavedPlaybackState {
            track: track.clone(),
            position_ms,
        };
        let json = serde_json::to_string(&state)?;
        self.set_setting("last_playback_state", &json)
    }

    pub fn get_playback_state(&self) -> Result<Option<SavedPlaybackState>> {
        if let Some(json) = self.get_setting("last_playback_state")?
            && let Ok(state) = serde_json::from_str(&json)
        {
            return Ok(Some(state));
        }
        Ok(None)
    }

    /// Remembers where a long track was left.
    pub fn save_track_position(&self, track_id: u64, position_ms: u64) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO track_positions (track_id, position_ms) VALUES (?1, ?2)
             ON CONFLICT(track_id) DO UPDATE SET
                position_ms = excluded.position_ms, updated_at = CURRENT_TIMESTAMP",
            params![track_id as i64, position_ms as i64],
        )?;
        Ok(())
    }

    pub fn track_position(&self, track_id: u64) -> Option<u64> {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            "SELECT position_ms FROM track_positions WHERE track_id = ?1",
            params![track_id as i64],
            |row| row.get::<_, i64>(0),
        )
        .ok()
        .map(|ms| ms.max(0) as u64)
    }

    pub fn forget_track_position(&self, track_id: u64) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "DELETE FROM track_positions WHERE track_id = ?1",
            params![track_id as i64],
        )?;
        Ok(())
    }

    /// Stores what plays next, so the queue survives a restart.
    pub fn save_queue(&self, items: &[Track], pool: &[Track]) -> Result<()> {
        let slim = |tracks: &[Track]| -> Vec<Track> {
            tracks
                .iter()
                .take(MAX_SAVED_QUEUE)
                .map(Track::slim)
                .collect()
        };
        let saved = SavedQueue {
            items: slim(items),
            pool: slim(pool),
        };
        self.set_setting("playback_queue", &serde_json::to_string(&saved)?)
    }

    pub fn get_queue(&self) -> Option<SavedQueue> {
        let json = self.get_setting("playback_queue").ok()??;
        serde_json::from_str(&json).ok()
    }

    pub fn get_user_top_genres(&self, limit: usize) -> Result<Vec<String>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            r#"
            SELECT json_payload FROM cached_tracks WHERE is_liked = 1
            UNION ALL
            SELECT c.json_payload
            FROM playback_history h
            JOIN cached_tracks c ON h.track_id = c.id
            LIMIT 100
            "#,
        )?;
        let rows = stmt.query_map([], |row| {
            let json_str: String = row.get(0)?;
            Ok(json_str)
        })?;

        let mut genre_counts: std::collections::HashMap<String, usize> =
            std::collections::HashMap::new();

        for row in rows {
            if let Ok(json_str) = row
                && let Ok(val) = serde_json::from_str::<serde_json::Value>(&json_str)
            {
                if let Some(g) = val.get("genre").and_then(|v| v.as_str()) {
                    let trimmed = g.trim();
                    if !trimmed.is_empty() && trimmed.len() > 2 && trimmed.to_lowercase() != "none"
                    {
                        *genre_counts.entry(trimmed.to_string()).or_insert(0) += 3;
                    }
                }
                if let Some(tags) = val.get("tag_list").and_then(|v| v.as_str()) {
                    for tag in split_tags(tags) {
                        *genre_counts.entry(tag.to_string()).or_insert(0) += 1;
                    }
                }
            }
        }

        // A genre counts three points per track, a tag one: tags need to recur to become a category
        let mut sorted_genres: Vec<(String, usize)> = genre_counts
            .into_iter()
            .filter(|(_, points)| *points >= 3)
            .collect();
        sorted_genres.sort_by_key(|g| std::cmp::Reverse(g.1));

        let top: Vec<String> = sorted_genres
            .into_iter()
            .take(limit)
            .map(|(g, _)| g)
            .collect();

        Ok(top)
    }

    // -------------------------------------------------------------------------
    // Personal Timestamped Bookmarks
    // -------------------------------------------------------------------------

    pub fn add_bookmark(&self, track_id: u64, timestamp_ms: u64, note: &str) -> Result<i64> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO bookmarks (track_id, timestamp_ms, note, created_at) VALUES (?1, ?2, ?3, CURRENT_TIMESTAMP)",
            params![track_id as i64, timestamp_ms as i64, note],
        )?;
        Ok(conn.last_insert_rowid())
    }

    pub fn get_bookmarks(&self, track_id: u64) -> Result<Vec<Bookmark>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT id, track_id, timestamp_ms, note, created_at FROM bookmarks WHERE track_id = ?1 ORDER BY timestamp_ms ASC",
        )?;
        let rows = stmt.query_map([track_id as i64], |row| {
            Ok(Bookmark {
                id: row.get(0)?,
                track_id: row.get::<_, i64>(1)? as u64,
                timestamp_ms: row.get::<_, i64>(2)? as u64,
                note: row.get(3)?,
                created_at: row.get(4)?,
            })
        })?;

        let mut list = Vec::new();
        for r in rows {
            list.push(r?);
        }
        Ok(list)
    }

    pub fn update_bookmark_note(&self, bookmark_id: i64, note: &str) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE bookmarks SET note = ?1 WHERE id = ?2",
            params![note, bookmark_id],
        )?;
        Ok(())
    }

    pub fn delete_bookmark(&self, bookmark_id: i64) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute("DELETE FROM bookmarks WHERE id = ?1", params![bookmark_id])?;
        Ok(())
    }

    // -------------------------------------------------------------------------
    // Offline Stash (Local Caching)
    // -------------------------------------------------------------------------

    pub fn save_stashed_track(&self, track: &Track, file_path: &str, file_size: u64) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        let payload = serde_json::to_string(track)?;
        conn.execute(
            r#"
            INSERT INTO stashed_tracks (track_id, file_path, file_size, json_payload, stashed_at)
            VALUES (?1, ?2, ?3, ?4, CURRENT_TIMESTAMP)
            ON CONFLICT(track_id) DO UPDATE SET
                file_path = excluded.file_path,
                file_size = excluded.file_size,
                json_payload = excluded.json_payload,
                stashed_at = CURRENT_TIMESTAMP
            "#,
            params![track.id as i64, file_path, file_size as i64, payload],
        )?;
        Ok(())
    }

    pub fn get_stashed_tracks(&self) -> Result<Vec<(Track, String, u64)>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT json_payload, file_path, file_size FROM stashed_tracks ORDER BY stashed_at DESC",
        )?;
        let rows = stmt.query_map([], |row| {
            let json_str: String = row.get(0)?;
            let file_path: String = row.get(1)?;
            let file_size: i64 = row.get(2)?;
            Ok((json_str, file_path, file_size as u64))
        })?;

        let mut list = Vec::new();
        for r in rows {
            let (json_str, file_path, file_size) = r?;
            if let Ok(track) = serde_json::from_str::<Track>(&json_str) {
                list.push((track, file_path, file_size));
            }
        }
        Ok(list)
    }

    pub fn stashed_track_ids(&self) -> std::collections::HashSet<u64> {
        let conn = self.conn.lock().unwrap();
        let Ok(mut stmt) = conn.prepare("SELECT track_id FROM stashed_tracks") else {
            return Default::default();
        };
        stmt.query_map([], |row| row.get::<_, i64>(0))
            .map(|ids| ids.flatten().map(|id| id as u64).collect())
            .unwrap_or_default()
    }

    pub fn is_track_stashed(&self, track_id: u64) -> bool {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            "SELECT file_path FROM stashed_tracks WHERE track_id = ?1",
            params![track_id as i64],
            |row| row.get::<_, String>(0),
        )
        .map(|path| std::path::Path::new(&path).exists())
        .unwrap_or(false)
    }

    pub fn get_stashed_file_path(&self, track_id: u64) -> Option<String> {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            "SELECT file_path FROM stashed_tracks WHERE track_id = ?1",
            params![track_id as i64],
            |row| row.get::<_, String>(0),
        )
        .ok()
        .filter(|p| std::path::Path::new(p).exists())
    }

    /// Earlier versions could save an HLS playlist (text) as a finished "download". Removes those
    /// entries so the tracks can be downloaded again, and returns how many there were.
    pub fn remove_broken_stashes(&self) -> Result<usize> {
        use std::io::Read;
        let mut removed = 0;
        for (track, path, _) in self.get_stashed_tracks()? {
            let mut head = [0u8; 7];
            let is_playlist = fs::File::open(&path)
                .and_then(|mut f| f.read_exact(&mut head))
                .is_ok()
                && &head == b"#EXTM3U";
            if is_playlist {
                let _ = fs::remove_file(&path);
                self.remove_stashed_track(track.id)?;
                removed += 1;
            }
        }
        Ok(removed)
    }

    pub fn remove_stashed_track(&self, track_id: u64) -> Result<Option<String>> {
        let conn = self.conn.lock().unwrap();
        let file_path: Option<String> = conn
            .query_row(
                "SELECT file_path FROM stashed_tracks WHERE track_id = ?1",
                params![track_id as i64],
                |row| row.get(0),
            )
            .ok();

        conn.execute(
            "DELETE FROM stashed_tracks WHERE track_id = ?1",
            params![track_id as i64],
        )?;
        Ok(file_path)
    }
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct Bookmark {
    pub id: i64,
    pub track_id: u64,
    pub timestamp_ms: u64,
    pub note: String,
    pub created_at: String,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct SavedQueue {
    pub items: Vec<Track>,
    /// The list playback started from, for Repeat All and for turning shuffle off.
    pub pool: Vec<Track>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct SavedPlaybackState {
    pub track: Track,
    pub position_ms: u64,
}

/// Splits SoundCloud's tag list: space-separated, with multi-word tags in double quotes. Many
/// uploaders separate with commas instead, which would otherwise show up as one long "genre".
fn split_tags(tag_list: &str) -> impl Iterator<Item = &str> {
    tag_list
        .split('"')
        .enumerate()
        .flat_map(|(i, part)| {
            let quoted = i % 2 == 1;
            part.split(move |c: char| c == ',' || (!quoted && c.is_whitespace()))
        })
        .map(|tag| tag.trim_matches(|c: char| c.is_whitespace() || c == '\'' || c == '#'))
        .filter(|tag| (3..=24).contains(&tag.chars().count()))
        .filter(|tag| !tag.chars().all(char::is_numeric))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tags_are_split_on_spaces_commas_and_quotes() {
        let tags = |s| split_tags(s).collect::<Vec<_>>();
        assert_eq!(
            tags(r#"viral "Hip Hop" 2026 lofi"#),
            ["viral", "Hip Hop", "lofi"]
        );
        assert_eq!(tags("song,viral,trending"), ["song", "viral", "trending"]);
        assert_eq!(
            tags(r#""banaye,punjabi" #Folk ab"#),
            ["banaye", "punjabi", "Folk"]
        );
        assert!(tags("").is_empty());
    }

    fn track(id: u64) -> Track {
        serde_json::from_value(serde_json::json!({ "id": id, "title": "t" })).unwrap()
    }

    fn tracks(ids: impl IntoIterator<Item = u64>) -> Vec<Track> {
        ids.into_iter().map(track).collect()
    }

    #[test]
    fn partial_sync_keeps_older_likes_and_applies_recent_unlikes() {
        let db = Database::new_in_memory().unwrap();
        db.sync_liked_tracks(&tracks(1..=10)).unwrap(); // 1 is the newest like
        // Only the newest five come back: 0 was just liked, 3 was unliked on the web
        db.merge_liked_tracks(&tracks([0, 1, 2, 4, 5]), false)
            .unwrap();
        let mut liked: Vec<u64> = db.get_liked_track_ids().into_iter().collect();
        liked.sort_unstable();
        assert_eq!(liked, vec![0, 1, 2, 4, 5, 6, 7, 8, 9, 10]);
        let order: Vec<u64> = db
            .get_liked_tracks()
            .unwrap()
            .iter()
            .map(|t| t.id)
            .collect();
        assert_eq!(order[..5], [0, 1, 2, 4, 5]);
    }

    #[test]
    fn likes_that_never_reached_soundcloud_survive_syncs() {
        let db = Database::new_in_memory().unwrap();
        db.sync_liked_tracks(&tracks([1, 2])).unwrap();
        db.cache_track(&track(9), true).unwrap();
        db.set_like_pending(9, true).unwrap();
        db.set_track_liked(2, false).unwrap();
        db.set_like_pending(2, false).unwrap();
        db.sync_liked_tracks(&tracks([1, 2])).unwrap();
        assert!(db.is_track_liked(9));
        assert!(!db.is_track_liked(2));
        db.clear_account_data().unwrap();
        assert!(db.get_liked_track_ids().is_empty());
    }

    #[test]
    fn partial_playlist_sync_keeps_cached_playlists() {
        let db = Database::new_in_memory().unwrap();
        let pl = |id: u64| serde_json::from_value(serde_json::json!({ "id": id })).unwrap();
        db.cache_playlists(&[pl(1), pl(2)]).unwrap();
        db.merge_playlists(&[pl(3), pl(2)]).unwrap();
        let ids: Vec<u64> = db
            .get_cached_playlists()
            .unwrap()
            .iter()
            .map(|p| p.id)
            .collect();
        assert_eq!(ids, vec![3, 2, 1]);
    }

    #[test]
    fn queue_and_positions_survive_a_restart() {
        let db = Database::new_in_memory().unwrap();
        assert!(db.get_queue().is_none());
        db.save_queue(&tracks([3, 4]), &tracks([1, 2, 3, 4]))
            .unwrap();
        let saved = db.get_queue().unwrap();
        assert_eq!(saved.items.iter().map(|t| t.id).collect::<Vec<_>>(), [3, 4]);
        assert_eq!(saved.pool.len(), 4);

        db.save_track_position(7, 60_000).unwrap();
        db.save_track_position(7, 90_000).unwrap();
        assert_eq!(db.track_position(7), Some(90_000));
        db.forget_track_position(7).unwrap();
        assert_eq!(db.track_position(7), None);
    }

    #[test]
    fn history_lists_each_track_once_and_prune_keeps_what_matters() {
        let db = Database::new_in_memory().unwrap();
        for id in 1..=4 {
            db.cache_track(&track(id), id == 3).unwrap();
        }
        for id in [1, 2, 1] {
            db.record_playback(id).unwrap();
        }
        let ids: Vec<u64> = db
            .get_playback_history(10)
            .unwrap()
            .iter()
            .map(|t| t.id)
            .collect();
        assert_eq!(ids, vec![1, 2]);
        db.prune().unwrap();
        assert!(db.is_track_liked(3));
        assert_eq!(db.get_playback_history(10).unwrap().len(), 2);
    }

    #[test]
    fn broken_hls_downloads_are_removed_but_real_audio_is_kept() {
        let db = Database::new_in_memory().unwrap();
        let dir = std::env::temp_dir().join(format!("cloudpulse_stash_{}", fastrand::u64(..)));
        fs::create_dir_all(&dir).unwrap();
        let (bad, good) = (dir.join("1.m4a"), dir.join("2.m4a"));
        fs::write(&bad, b"#EXTM3U\n#EXT-X-VERSION:3").unwrap();
        fs::write(&good, b"\0\0\0\x18ftypiso5").unwrap();
        db.save_stashed_track(&track(1), bad.to_str().unwrap(), 10)
            .unwrap();
        db.save_stashed_track(&track(2), good.to_str().unwrap(), 10)
            .unwrap();
        assert_eq!(db.remove_broken_stashes().unwrap(), 1);
        assert!(!bad.exists() && good.exists());
        assert!(!db.is_track_stashed(1) && db.is_track_stashed(2));
        fs::remove_dir_all(&dir).unwrap();
    }
}
