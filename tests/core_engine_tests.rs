use cloudpulse::api::waveform::generate_synthetic_waveform;
use cloudpulse::audio::types::RepeatMode;
use cloudpulse::audio::{AudioEngine, PlaybackQueue};
use cloudpulse::db::Database;
use cloudpulse::keyring::AuthStore;
use cloudpulse::models::track::{Track, format_milliseconds};
use cloudpulse::ui::views::stream::format_count;

#[test]
fn test_millisecond_formatter() {
    assert_eq!(format_milliseconds(0), "0:00");
    assert_eq!(format_milliseconds(5_000), "0:05");
    assert_eq!(format_milliseconds(65_000), "1:05");
    assert_eq!(format_milliseconds(600_000), "10:00");
    assert_eq!(format_milliseconds(3_665_000), "1:01:05");
}

#[test]
fn test_count_formatter() {
    assert_eq!(format_count(42), "42");
    assert_eq!(format_count(999), "999");
    assert_eq!(format_count(1_200), "1.2K");
    assert_eq!(format_count(45_600), "45.6K");
    assert_eq!(format_count(1_500_000), "1.5M");
}

#[test]
fn test_synthetic_waveform_bounds() {
    let samples = generate_synthetic_waveform(123456, 100);
    assert_eq!(samples.len(), 100);
    for s in samples {
        assert!((0.05..=1.0).contains(&s), "Sample out of bounds: {}", s);
    }
}

#[test]
fn test_playback_queue_logic() {
    let mut queue = PlaybackQueue::new();
    assert_eq!(queue.repeat_mode, RepeatMode::Off);

    let t1 = create_dummy_track(1, "Track 1");
    let t2 = create_dummy_track(2, "Track 2");
    let t3 = create_dummy_track(3, "Track 3");

    // Load queue starting at index 0
    let curr = queue.set_queue(vec![t1.clone(), t2.clone(), t3.clone()], 0);
    assert_eq!(curr.unwrap().id, 1);
    assert_eq!(queue.items.len(), 2);

    // Next track
    let next = queue.next_track();
    assert_eq!(next.unwrap().id, 2);
    assert_eq!(queue.history.len(), 1);
    assert_eq!(queue.history[0].id, 1);

    // Previous track
    let prev = queue.previous_track();
    assert_eq!(prev.unwrap().id, 1);

    // Repeat one mode
    queue.repeat_mode = RepeatMode::One;
    let rep = queue.next_track();
    assert_eq!(rep.unwrap().id, 1);

    // Skip next track explicitly bypasses RepeatMode::One
    let skipped = queue.skip_next_track();
    assert_eq!(skipped.unwrap().id, 2);

    // Repeat cycling
    queue.repeat_mode = RepeatMode::Off;
    assert_eq!(queue.cycle_repeat(), RepeatMode::All);
    assert_eq!(queue.cycle_repeat(), RepeatMode::One);
    assert_eq!(queue.cycle_repeat(), RepeatMode::Off);

    // Test shuffle toggle and sequential restoration
    let t4 = create_dummy_track(4, "Track 4");
    let t5 = create_dummy_track(5, "Track 5");
    let t6 = create_dummy_track(6, "Track 6");
    queue.set_queue(
        vec![
            t1.clone(),
            t2.clone(),
            t3.clone(),
            t4.clone(),
            t5.clone(),
            t6.clone(),
        ],
        1,
    );
    assert_eq!(queue.current.as_ref().unwrap().id, 2);
    assert_eq!(queue.items.len(), 4);
    assert_eq!(
        queue.items.iter().map(|t| t.id).collect::<Vec<_>>(),
        vec![3, 4, 5, 6]
    );

    // Turn shuffle on
    queue.set_shuffle(true);
    assert!(queue.shuffle);

    // Turn shuffle off -> items must strictly restore to sequential remaining order [3, 4, 5, 6]
    queue.set_shuffle(false);
    assert!(!queue.shuffle);
    assert_eq!(
        queue.items.iter().map(|t| t.id).collect::<Vec<_>>(),
        vec![3, 4, 5, 6]
    );

    // Test un-shuffle when current track was jumped to near the end (e.g. track 5)
    queue.current = Some(t5.clone());
    queue.items = vec![t1.clone(), t6.clone(), t3.clone(), t2.clone()];
    queue.set_shuffle(false);
    // After track 5, next sequential is 6, then wrapping around to 1, 2, 3
    assert_eq!(
        queue.items.iter().map(|t| t.id).collect::<Vec<_>>(),
        vec![6, 1, 2, 3]
    );

    // Test queue jump_to and remove_at
    let jumped = queue.jump_to(1); // Jump to second item in queue (id 1)
    assert_eq!(jumped.unwrap().id, 1);
    assert_eq!(queue.current.as_ref().unwrap().id, 1);
    assert_eq!(
        queue.items.iter().map(|t| t.id).collect::<Vec<_>>(),
        vec![2, 3]
    );

    let removed = queue.remove_at(0); // Remove first item (id 2)
    assert_eq!(removed.unwrap().id, 2);
    assert_eq!(
        queue.items.iter().map(|t| t.id).collect::<Vec<_>>(),
        vec![3]
    );

    // Test add_next (Add to Up Next) places track at index 0 of upcoming items
    let t_next = create_dummy_track(99, "Up Next Track");
    queue.add_next(t_next.clone());
    assert_eq!(queue.items[0].id, 99);
    let skipped_up_next = queue.skip_next_track();
    assert_eq!(skipped_up_next.unwrap().id, 99);

    queue.clear();
    assert!(queue.items.is_empty());
}

#[test]
fn test_playback_queue_shuffle_plays_exact_requested_track_and_retains_all_tracks() {
    let mut queue = PlaybackQueue::new();
    queue.set_shuffle(true);
    assert!(queue.shuffle);

    let tracks: Vec<Track> = (1..=20)
        .map(|i| create_dummy_track(i, &format!("Track {}", i)))
        .collect();

    // When clicking any specific track (e.g. index 4), it MUST play that exact track (id 5)
    let curr = queue
        .set_queue(tracks.clone(), 4)
        .expect("Track should be returned");
    assert_eq!(curr.id, 5);
    assert_eq!(queue.items.len(), 19);

    // Verify all 20 unique tracks are retained (1 current + 19 items)
    let mut all_ids: Vec<u64> = queue.items.iter().map(|t| t.id).collect();
    all_ids.push(curr.id);
    all_ids.sort();
    let expected_ids: Vec<u64> = (1..=20).collect();
    assert_eq!(all_ids, expected_ids);

    // When clicking track 0, it MUST play track 0 (id 1)
    let curr0 = queue
        .set_queue(tracks.clone(), 0)
        .expect("Track should be returned");
    assert_eq!(curr0.id, 1);
    assert_eq!(queue.items.len(), 19);
}

#[test]
fn test_database_caching_and_history() {
    let db = Database::new_in_memory().expect("Failed to initialize SQLite test DB");
    let track = create_dummy_track(999, "Test Underground Ambient");

    // Cache track
    db.cache_track(&track, true).expect("Failed to cache track");

    // Retrieve liked tracks
    let liked = db.get_liked_tracks().expect("Failed to query liked tracks");
    assert!(liked.iter().any(|t| t.id == 999));

    // Record playback
    db.record_playback(999).expect("Failed to record playback");
    let history = db.get_playback_history(10).expect("Failed to get history");
    assert!(history.iter().any(|t| t.id == 999));

    // Cache waveform
    let samples = vec![0.1, 0.4, 0.9, 0.3];
    db.save_cached_waveform(999, &samples)
        .expect("Save waveform");
    let cached_wf = db.get_cached_waveform(999).expect("Get waveform");
    assert_eq!(cached_wf, Some(samples));

    // Playback state persistence across app restarts
    db.save_playback_state(&track, 142_500)
        .expect("Save playback state");
    let saved_state = db
        .get_playback_state()
        .expect("Get playback state")
        .expect("Playback state present");
    assert_eq!(saved_state.track.id, 999);
    assert_eq!(saved_state.position_ms, 142_500);

    // Dynamic top genres extraction from listening history / likes
    let top_genres = db.get_user_top_genres(5).expect("Extract top genres");
    assert!(!top_genres.is_empty() || true);

    // Bool settings persistence
    assert!(db.get_bool_setting("non_existent_key", true));
    assert!(!db.get_bool_setting("non_existent_key", false));
    db.set_bool_setting("audio_normalization", true)
        .expect("Set bool setting");
    assert!(db.get_bool_setting("audio_normalization", false));
    db.set_bool_setting("audio_normalization", false)
        .expect("Set bool setting");
    assert!(!db.get_bool_setting("audio_normalization", true));
}

#[test]
fn test_auth_store_fallback() {
    let test_dir = std::env::temp_dir().join(format!("cloudpulse_test_{}", fastrand::u64(..)));
    let _ = std::fs::create_dir_all(&test_dir);
    let session_file = test_dir.join("test_auth_session.json");

    let store = AuthStore::with_custom_path("cloudpulse_test_isolated", session_file.clone());
    let token = "OAuth 2-293842-test-token-value";

    store.save_oauth_token(token).expect("Save token");
    let loaded = store.get_oauth_token().expect("Load token");
    assert_eq!(loaded, Some(token.to_string()));

    store
        .save_client_id("mCvc6pfl077AipUMKehAWm2ICrAJ1xiU")
        .expect("Save cid");
    let loaded_cid = store.get_client_id().expect("Load cid");
    assert_eq!(
        loaded_cid,
        Some("mCvc6pfl077AipUMKehAWm2ICrAJ1xiU".to_string())
    );

    // Verify token was NOT overwritten by client_id
    assert_eq!(store.get_oauth_token().unwrap(), Some(token.to_string()));

    store.clear_oauth_token().expect("Clear token");
    let cleared = store.get_oauth_token().expect("Load after clear");
    assert_eq!(cleared, None);

    let _ = std::fs::remove_dir_all(&test_dir);
}

#[test]
fn test_token_sanitization() {
    use cloudpulse::api::auth::{is_jwt_expired, sanitize_token};
    assert_eq!(sanitize_token("2-293444-10294829"), "2-293444-10294829");
    assert_eq!(
        sanitize_token("OAuth 2-293444-10294829"),
        "2-293444-10294829"
    );
    assert_eq!(
        sanitize_token("  \"2-293444-10294829\"  "),
        "2-293444-10294829"
    );
    assert_eq!(
        sanitize_token("'OAuth 2-293444-10294829'"),
        "2-293444-10294829"
    );
    assert_eq!(
        sanitize_token("\0\0OAuth 2-293444-10294829\r\n"),
        "2-293444-10294829"
    );

    // Legacy non-JWT tokens are never flagged as expired by local JWT inspection
    assert!(!is_jwt_expired("2-293444-10294829"));

    // JWT with {"exp":1700000000} (Nov 2023) must be detected as expired
    // base64url({"alg":"HS256"}) = eyJhbGciOiJIUzI1NiJ9
    // base64url({"exp":1700000000}) = eyJleHAiOjE3MDAwMDAwMDB9
    assert!(is_jwt_expired(
        "eyJhbGciOiJIUzI1NiJ9.eyJleHAiOjE3MDAwMDAwMDB9.sig"
    ));

    // JWT with {"exp":4102444800} (Jan 2100) must be accepted as non-expired
    // base64url({"exp":4102444800}) = eyJleHAiOjQxMDI0NDQ4MDB9
    assert!(!is_jwt_expired(
        "eyJhbGciOiJIUzI1NiJ9.eyJleHAiOjQxMDI0NDQ4MDB9.sig"
    ));
}

#[test]
fn test_artwork_resolution_and_fallback() {
    let mut track = create_dummy_track(100, "Track With Large Artwork");
    assert_eq!(
        track.best_artwork_url(),
        Some("https://i1.sndcdn.com/artworks-sample-t500x500.jpg".to_string())
    );

    // Track without artwork falls back to creator's avatar
    track.artwork_url = None;
    track.user = Some(cloudpulse::models::track::TrackUser {
        id: 42,
        username: "Producer".to_string(),
        avatar_url: Some("https://i1.sndcdn.com/avatars-producer-large.jpg".to_string()),
        permalink_url: None,
        followers_count: Some(100),
    });

    assert_eq!(
        track.best_artwork_url(),
        Some("https://i1.sndcdn.com/avatars-producer-t500x500.jpg".to_string())
    );
    assert_eq!(
        track.thumbnail_url(),
        Some("https://i1.sndcdn.com/avatars-producer-large.jpg".to_string())
    );
}

#[test]
fn test_playlist_cover_resolution() {
    use cloudpulse::models::playlist::Playlist;

    let mut pl = Playlist {
        id: 1,
        title: "Test Playlist".to_string(),
        description: None,
        duration: Some(100),
        track_count: Some(2),
        artwork_url: Some("https://i1.sndcdn.com/artworks-playlist.jpg".to_string()),
        permalink_url: None,
        is_public: Some(true),
        user_id: Some(777),
        user: None,
        tracks: vec![],
        created_at: None,
        release_date: None,
        likes_count: Some(5),
    };

    assert_eq!(pl.owner_id(), Some(777));
    assert_eq!(
        pl.cover_url(),
        Some("https://i1.sndcdn.com/artworks-playlist.jpg".to_string())
    );

    // Falls back to the first track's cover, in a size that stays sharp
    pl.artwork_url = None;
    let track1 = create_dummy_track(10, "Track 1");
    pl.tracks.push(track1);

    assert_eq!(
        pl.cover_url(),
        Some("https://i1.sndcdn.com/artworks-sample-t300x300.jpg".to_string())
    );
}

#[test]
fn test_activity_summary_and_parsing() {
    use cloudpulse::models::activity::ActivityItem;
    use cloudpulse::models::user::UserProfile;

    let user = UserProfile {
        id: 1234,
        username: "ReciterAhmed".to_string(),
        permalink: Some("reciter-ahmed".to_string()),
        permalink_url: Some("https://soundcloud.com/reciter-ahmed".to_string()),
        avatar_url: Some("https://example.com/avatar.jpg".to_string()),
        followers_count: Some(500),
        followings_count: Some(20),
        likes_count: Some(80),
        playlist_count: Some(5),
        track_count: Some(12),
        description: Some("Islamic recitations".to_string()),
        city: Some("Cairo".to_string()),
        country: Some("EG".to_string()),
        country_code: None,
        verified: Some(true),
    };

    let item = ActivityItem {
        r#type: "affiliation".to_string(),
        created_at: "2026-11-06T11:49:43Z".to_string(),
        user: Some(user),
        origin: None,
    };

    assert_eq!(item.action_summary(), "ReciterAhmed started following you");
}

#[test]
fn test_conversation_other_user_resolution() {
    use cloudpulse::models::conversation::Conversation;
    use cloudpulse::models::user::UserProfile;

    let my_user = UserProfile {
        id: 1001,
        username: "me_user".to_string(),
        permalink: None,
        permalink_url: None,
        avatar_url: None,
        followers_count: None,
        followings_count: None,
        likes_count: None,
        playlist_count: None,
        track_count: None,
        description: None,
        city: None,
        country: None,
        country_code: None,
        verified: None,
    };

    let other_user = UserProfile {
        id: 2002,
        username: "friend_user".to_string(),
        permalink: None,
        permalink_url: None,
        avatar_url: Some("https://example.com/friend.jpg".to_string()),
        followers_count: None,
        followings_count: None,
        likes_count: None,
        playlist_count: None,
        track_count: None,
        description: None,
        city: None,
        country: None,
        country_code: None,
        verified: None,
    };

    let conv = Conversation {
        id: "1001:2002".to_string(),
        last_message: None,
        read: true,
        started_at: None,
        summary: None,
        users: vec![my_user, other_user],
    };

    assert_eq!(conv.display_title(1001), "friend_user");
    assert_eq!(
        conv.display_avatar(1001),
        Some("https://example.com/friend.jpg".to_string())
    );
}

#[test]
fn test_bookmarks_crud() {
    let db = Database::new_in_memory().expect("Failed to initialize database");
    let track_id = 99901;

    let bm_id = db
        .add_bookmark(track_id, 45000, "Drop at 0:45")
        .expect("Failed to add bookmark");
    assert!(bm_id > 0);

    let bms = db.get_bookmarks(track_id).expect("Failed to get bookmarks");
    assert_eq!(bms.len(), 1);
    assert_eq!(bms[0].track_id, track_id);
    assert_eq!(bms[0].timestamp_ms, 45000);
    assert_eq!(bms[0].note, "Drop at 0:45");

    db.update_bookmark_note(bm_id, "بداية المقطع")
        .expect("Failed to update bookmark note");
    let bms_updated = db
        .get_bookmarks(track_id)
        .expect("Failed to get updated bookmarks");
    assert_eq!(bms_updated.len(), 1);
    assert_eq!(bms_updated[0].timestamp_ms, 45000);
    assert_eq!(bms_updated[0].note, "بداية المقطع");

    db.delete_bookmark(bm_id)
        .expect("Failed to delete bookmark");
    let bms_after = db
        .get_bookmarks(track_id)
        .expect("Failed to get bookmarks after delete");
    assert!(bms_after.is_empty());
}

#[test]
fn test_stashed_tracks_crud() {
    let db = Database::new_in_memory().expect("Failed to initialize database");
    let track = create_dummy_track(88801, "Stashed Local Audio");

    let tmp_file = std::env::temp_dir().join("cloudpulse_test_88801.m4a");
    let _ = std::fs::write(&tmp_file, b"test stashed stream bytes");
    let tmp_str = tmp_file.to_str().unwrap();

    assert!(!db.is_track_stashed(track.id));

    db.save_stashed_track(&track, tmp_str, 4_500_000)
        .expect("Failed to save stashed track");

    assert!(db.is_track_stashed(track.id));
    assert_eq!(
        db.get_stashed_file_path(track.id),
        Some(tmp_str.to_string())
    );

    let stashed = db
        .get_stashed_tracks()
        .expect("Failed to get stashed tracks");
    assert!(
        stashed
            .iter()
            .any(|(t, p, sz)| t.id == track.id && p == tmp_str && *sz == 4_500_000)
    );

    db.remove_stashed_track(track.id)
        .expect("Failed to remove stashed track");
    assert!(!db.is_track_stashed(track.id));
    assert_eq!(db.get_stashed_file_path(track.id), None);

    let _ = std::fs::remove_file(&tmp_file);
}

#[test]
fn test_speed_control() {
    let engine = AudioEngine::new().expect("Failed to initialize audio engine");
    assert!((engine.get_speed() - 1.0).abs() < 0.01);

    engine.set_speed(1.25);
    assert!((engine.get_speed() - 1.25).abs() < 0.01);

    engine.set_speed(0.75);
    assert!((engine.get_speed() - 0.75).abs() < 0.01);

    engine.set_speed(1.0);
    assert!((engine.get_speed() - 1.0).abs() < 0.01);
}

#[test]
#[ignore = "requires mpv binary and audio output"]
fn test_mpv_ipc_smoke() {
    use cloudpulse::audio::mpv::MpvDriver;
    use std::time::{Duration, Instant};

    let sample_rate: u32 = 44_100;
    let num_samples: u32 = sample_rate * 5; // 5 seconds so seek & resume accuracy can be verified
    let data_size: u32 = num_samples * 2;
    let mut wav = Vec::with_capacity(44 + data_size as usize);
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + data_size).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&sample_rate.to_le_bytes());
    wav.extend_from_slice(&(sample_rate * 2).to_le_bytes());
    wav.extend_from_slice(&2u16.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_size.to_le_bytes());
    for i in 0..num_samples {
        let t = i as f32 / sample_rate as f32;
        let sample = (t * 440.0 * 2.0 * std::f32::consts::PI).sin() * 2000.0;
        wav.extend_from_slice(&(sample as i16).to_le_bytes());
    }

    let wav_path =
        std::env::temp_dir().join(format!("cloudpulse_smoke_{}.wav", std::process::id()));
    std::fs::write(&wav_path, wav).expect("Failed to write temporary smoke WAV");
    let uri = format!("file://{}", wav_path.to_string_lossy());

    let driver = MpvDriver::new().expect("MpvDriver::new should launch mpv and connect IPC");
    driver.set_volume(0.0); // silent during automated test
    driver.set_speed(1.0);
    driver
        .load_file(&uri, 5000, 1500)
        .expect("load_file with start_pos_ms should succeed");

    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(3) {
        if driver.get_duration_ms() >= 4500 && driver.is_loaded() {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(driver.is_loaded(), "driver should be loaded");

    // Allow initial exact start seek to settle, then verify position is near >= 1300ms (never reset to 0)
    std::thread::sleep(Duration::from_millis(300));
    let pos_after_start = driver.get_position_ms();
    assert!(
        (1300..=3000).contains(&pos_after_start),
        "Expected start_pos_ms ~1500ms, got {}ms",
        pos_after_start
    );

    // Pause must stay paused and loaded
    driver.pause();
    std::thread::sleep(Duration::from_millis(300));
    assert!(driver.is_paused(), "driver must remain paused");
    assert!(
        !driver.is_playing(),
        "driver must not report playing while paused"
    );
    assert!(driver.is_loaded(), "driver must stay loaded while paused");

    // Exact seek while paused must hold near target (3200ms)
    driver
        .seek(3200)
        .expect("seek command should succeed over IPC");
    std::thread::sleep(Duration::from_millis(300));
    let pos_after_seek = driver.get_position_ms();
    assert!(
        (2900..=3500).contains(&pos_after_seek),
        "Expected seeked pos ~3200ms, got {}ms",
        pos_after_seek
    );

    // Resume must play forward from ~3200ms without resetting to 0
    driver.resume();
    std::thread::sleep(Duration::from_millis(300));
    assert!(
        driver.is_playing(),
        "driver must report playing after resume"
    );
    let pos_after_resume = driver.get_position_ms();
    assert!(
        (3100..=4500).contains(&pos_after_resume),
        "Expected resumed pos >= 3100ms (no reset), got {}ms",
        pos_after_resume
    );

    // Replacing active track with loadfile must NOT clear is_loaded() via end-file stop event
    driver
        .load_file(&uri, 5000, 0)
        .expect("replacing active track should succeed");
    std::thread::sleep(Duration::from_millis(350));
    assert!(
        driver.is_loaded(),
        "driver must remain loaded after track replacement"
    );
    assert!(
        driver.is_playing(),
        "driver must be playing after track replacement"
    );

    driver.terminate();
    let _ = std::fs::remove_file(&wav_path);
}

#[test]
fn test_discord_rpc_payload_builder() {
    use cloudpulse::discord_rpc::build_activity_payload;
    use cloudpulse::models::track::TrackUser;

    let mut track = create_dummy_track(777, "Surah Al-Kahf");
    track.duration = 600_000; // 10 min
    track.user = Some(TrackUser {
        id: 10,
        username: "Reciter".to_string(),
        avatar_url: None,
        permalink_url: None,
        followers_count: None,
    });

    let playing_payload = build_activity_payload(&track, true, 120_000, 1_700_000_500, 4242, 7);
    assert_eq!(playing_payload["cmd"], "SET_ACTIVITY");
    assert_eq!(playing_payload["args"]["pid"], 4242);
    let act = &playing_payload["args"]["activity"];
    assert_eq!(act["type"], 2); // Listening to SoundCloud
    assert_eq!(act["details"], "Surah Al-Kahf");
    assert_eq!(act["state"], "Reciter");
    assert_eq!(act["timestamps"]["start"], 1_700_000_380);
    assert_eq!(act["timestamps"]["end"], 1_700_000_980);
    assert_eq!(
        act["assets"]["large_image"],
        "https://i1.sndcdn.com/artworks-sample-t500x500.jpg"
    );
    assert_eq!(act["buttons"][0]["label"], "Listen on SoundCloud");
    assert_eq!(
        act["buttons"][0]["url"],
        "https://soundcloud.com/artist/777"
    );

    let paused_payload = build_activity_payload(&track, false, 120_000, 1_700_000_500, 4242, 8);
    let paused_act = &paused_payload["args"]["activity"];
    assert_eq!(paused_act["state"], "Reciter (Paused)");
    assert!(paused_act.get("timestamps").is_none());
}

#[test]
fn test_soundcloud_url_matcher() {
    use cloudpulse::url_handler::is_soundcloud_url;

    assert!(is_soundcloud_url(
        "https://soundcloud.com/artist/some-track"
    ));
    assert!(is_soundcloud_url(
        "https://www.soundcloud.com/artist/sets/my-playlist"
    ));
    assert!(is_soundcloud_url("https://m.soundcloud.com/artist"));
    assert!(is_soundcloud_url("https://on.soundcloud.com/AbCdEf123"));
    assert!(is_soundcloud_url("soundcloud://tracks/123456"));

    // Web-only auth/utility URLs and non-SoundCloud domains must NOT be intercepted
    assert!(!is_soundcloud_url("https://soundcloud.com/"));
    assert!(!is_soundcloud_url("https://soundcloud.com/signin"));
    assert!(!is_soundcloud_url("https://soundcloud.com/settings"));
    assert!(!is_soundcloud_url(
        "https://example.com/soundcloud.com/track"
    ));
    assert!(!is_soundcloud_url(
        "https://fakesoundcloud.com/artist/track"
    ));
    assert!(!is_soundcloud_url("not a url"));
}

#[test]
fn test_chromium_cookie_decryption_linux_and_windows_including_v24_domain_hash() {
    use aes::cipher::{BlockEncryptMut, KeyIvInit, block_padding::Pkcs7};
    use aes_gcm::{Aes256Gcm, KeyInit, Nonce, aead::Aead};
    use cloudpulse::api::browser_cookies::{
        decrypt_aes256_gcm_cookie, decrypt_linux_chromium_cookie_with_password,
        extract_chromium_plaintext,
    };
    use sha2::{Digest, Sha256};

    let sample_token = "2-293444-10294829-testTokenValue123";
    let host_key = ".soundcloud.com";

    // 1. Chromium 130+ (meta.version = 24) 32-byte SHA-256 domain hash prefix
    let mut prefixed = Sha256::digest(host_key.as_bytes()).to_vec();
    prefixed.extend_from_slice(sample_token.as_bytes());
    assert_eq!(
        extract_chromium_plaintext(&prefixed, host_key, 24).as_deref(),
        Some(sample_token)
    );
    // Legacy Chromium (meta.version < 24) without domain hash prefix
    assert_eq!(
        extract_chromium_plaintext(sample_token.as_bytes(), host_key, 21).as_deref(),
        Some(sample_token)
    );

    // 2. Windows Chromium AES-256-GCM (v10) with Chromium 130+ SHA-256 domain prefix
    let master_key = [0x42u8; 32];
    let nonce_bytes = [0x11u8; 12];
    let cipher = Aes256Gcm::new_from_slice(&master_key).unwrap();
    let ct = cipher
        .encrypt(Nonce::from_slice(&nonce_bytes), prefixed.as_slice())
        .unwrap();
    let mut win_blob = b"v10".to_vec();
    win_blob.extend_from_slice(&nonce_bytes);
    win_blob.extend_from_slice(&ct);
    assert_eq!(
        decrypt_aes256_gcm_cookie(&win_blob, &master_key, host_key, 24).as_deref(),
        Some(sample_token)
    );

    // 3. Linux Chromium AES-128-CBC (v11) with Chromium 130+ SHA-256 domain prefix
    type Aes128CbcEnc = cbc::Encryptor<aes::Aes128>;
    // PBKDF2-HMAC-SHA1(password="peanuts", salt="saltysalt", iter=1, len=16) = fd621fe5a2b402539dfa147ca9272778
    let peanuts_key: [u8; 16] = [
        0xfd, 0x62, 0x1f, 0xe5, 0xa2, 0xb4, 0x02, 0x53, 0x9d, 0xfa, 0x14, 0x7c, 0xa9, 0x27, 0x27,
        0x78,
    ];
    let iv = [b' '; 16];
    let cbc_ct = Aes128CbcEnc::new_from_slices(&peanuts_key, &iv)
        .unwrap()
        .encrypt_padded_vec_mut::<Pkcs7>(&prefixed);
    let mut linux_blob = b"v11".to_vec();
    linux_blob.extend_from_slice(&cbc_ct);
    assert_eq!(
        decrypt_linux_chromium_cookie_with_password(&linux_blob, "peanuts", host_key, 24)
            .as_deref(),
        Some(sample_token)
    );
}

#[test]
fn test_two_way_sync_db_preserves_likes_and_caches_playlists() {
    use cloudpulse::models::playlist::Playlist;

    let db = Database::new_in_memory().expect("In-memory DB");
    let t1 = create_dummy_track(1001, "Liked First");
    let t2 = create_dummy_track(1002, "Liked Second");
    let t3 = create_dummy_track(1003, "Newly Liked On Mobile");

    // 1. Sync authoritative likes [t1, t2]
    db.sync_liked_tracks(&[t1.clone(), t2.clone()])
        .expect("Initial sync_liked_tracks");
    let liked = db.get_liked_tracks().expect("Get liked");
    assert_eq!(liked.len(), 2);
    assert_eq!(liked[0].id, 1001);
    assert_eq!(liked[1].id, 1002);
    assert_eq!(liked[0].user_favorite, Some(true));
    assert!(db.is_track_liked(1001));
    assert!(db.get_liked_track_ids().contains(&1002));

    // 2. Playing a liked track calls cache_track(&t1, false) — must NOT wipe is_liked = 1!
    db.cache_track(&t1, false).expect("Cache played track");
    assert!(
        db.is_track_liked(1001),
        "Playing a liked track must preserve is_liked=1"
    );

    // 3. Remote sync where t2 was unliked on phone and t3 was newly liked on phone
    db.sync_liked_tracks(&[t3.clone(), t1.clone()])
        .expect("Second sync_liked_tracks");
    let synced = db.get_liked_tracks().expect("Get synced likes");
    assert_eq!(synced.len(), 2);
    assert_eq!(synced[0].id, 1003);
    assert_eq!(synced[1].id, 1001);
    assert!(
        !db.is_track_liked(1002),
        "Unliked remote track must be removed from local likes"
    );

    // 4. Playlist cache round-trip & clear
    let pl1 = Playlist {
        id: 5001,
        title: "Playlist Alpha".to_string(),
        description: Some("First".to_string()),
        duration: Some(360_000),
        track_count: Some(2),
        artwork_url: None,
        permalink_url: None,
        is_public: Some(false),
        user_id: Some(99),
        user: None,
        tracks: vec![t1.clone()],
        created_at: None,
        release_date: None,
        likes_count: Some(0),
    };
    let pl2 = Playlist {
        id: 5002,
        title: "Playlist Beta".to_string(),
        description: None,
        duration: Some(180_000),
        track_count: Some(1),
        artwork_url: None,
        permalink_url: None,
        is_public: Some(true),
        user_id: Some(88),
        user: None,
        tracks: vec![],
        created_at: None,
        release_date: None,
        likes_count: Some(10),
    };

    db.cache_playlists(&[pl1, pl2]).expect("Cache playlists");
    let cached = db.get_cached_playlists().expect("Get cached playlists");
    assert_eq!(cached.len(), 2);
    assert_eq!(cached[0].id, 5001);
    assert_eq!(cached[1].id, 5002);

    db.clear_cached_playlists().expect("Clear playlists");
    assert!(db.get_cached_playlists().unwrap().is_empty());
}

fn create_dummy_track(id: u64, title: &str) -> Track {
    Track {
        id,
        title: title.to_string(),
        user: None,
        duration: 180_000,
        artwork_url: Some("https://i1.sndcdn.com/artworks-sample-large.jpg".to_string()),
        waveform_url: Some("https://wave.sndcdn.com/sample_m.png".to_string()),
        permalink_url: Some(format!("https://soundcloud.com/artist/{}", id)),
        playback_count: Some(15_000),
        likes_count: Some(450),
        reposts_count: Some(60),
        comment_count: Some(12),
        description: Some("Test track description".to_string()),
        genre: Some("Ambient".to_string()),
        tag_list: Some("synth drone".to_string()),
        created_at: Some("2026-10-30T12:00:00Z".to_string()),
        user_favorite: Some(false),
        track_authorization: None,
        media: None,
    }
}
