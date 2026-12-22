use std::io::{Read, Write};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tracing::{debug, info};

use crate::models::track::Track;

/// Verified Discord Application ID named "SoundCloud"
const DISCORD_APP_ID: &str = "802958833214423081";

#[derive(Debug, Clone)]
pub enum DiscordCommand {
    SetEnabled(bool),
    UpdateActivity {
        track: Option<Track>,
        is_playing: bool,
        position_ms: u64,
    },
    Clear,
}

#[derive(Clone)]
pub struct DiscordRpc {
    tx: Sender<DiscordCommand>,
}

impl DiscordRpc {
    pub fn start(initial_enabled: bool) -> Self {
        let (tx, rx) = mpsc::channel::<DiscordCommand>();

        std::thread::spawn(move || {
            let mut enabled = initial_enabled;
            let mut client: Option<IpcConn> = None;
            let mut last_state: Option<(Option<Track>, bool, u64, std::time::Instant)> = None;
            let mut nonce_counter: u64 = 1;

            loop {
                let cmd = match rx.recv_timeout(Duration::from_secs(10)) {
                    Ok(c) => Some(c),
                    Err(RecvTimeoutError::Timeout) => None,
                    Err(RecvTimeoutError::Disconnected) => break,
                };

                if let Some(c) = cmd {
                    match c {
                        DiscordCommand::SetEnabled(en) => {
                            enabled = en;
                            if !enabled {
                                if let Some(ref mut conn) = client {
                                    let _ = send_clear_activity(conn, &mut nonce_counter);
                                }
                                client = None;
                                continue;
                            }
                        }
                        DiscordCommand::UpdateActivity {
                            track,
                            is_playing,
                            position_ms,
                        } => {
                            last_state =
                                Some((track, is_playing, position_ms, std::time::Instant::now()));
                        }
                        DiscordCommand::Clear => {
                            last_state = None;
                            if let Some(ref mut conn) = client {
                                let _ = send_clear_activity(conn, &mut nonce_counter);
                            }
                            continue;
                        }
                    }
                } else {
                    // Periodic reconnect only when enabled and we have an active track
                    if !enabled || client.is_some() || last_state.is_none() {
                        continue;
                    }
                }

                if !enabled {
                    continue;
                }

                if client.is_none() {
                    if let Some(conn) = connect_and_handshake() {
                        info!("Connected to Discord Rich Presence IPC (App: SoundCloud)");
                        client = Some(conn);
                    }
                }

                if let Some(ref mut conn) = client {
                    let res = match last_state {
                        Some((Some(ref track), is_playing, pos_ms, recorded_at)) => {
                            let effective_pos = if is_playing {
                                let advanced =
                                    pos_ms.saturating_add(recorded_at.elapsed().as_millis() as u64);
                                if track.duration > 0 {
                                    advanced.min(track.duration)
                                } else {
                                    advanced
                                }
                            } else {
                                pos_ms
                            };
                            send_set_activity(
                                conn,
                                track,
                                is_playing,
                                effective_pos,
                                &mut nonce_counter,
                            )
                        }
                        _ => send_clear_activity(conn, &mut nonce_counter),
                    };
                    if res.is_err() {
                        debug!("Discord IPC disconnected; will reconnect on next update");
                        client = None;
                    }
                }
            }
        });

        Self { tx }
    }

    pub fn set_enabled(&self, enabled: bool) {
        let _ = self.tx.send(DiscordCommand::SetEnabled(enabled));
    }

    pub fn update(&self, track: Option<Track>, is_playing: bool, position_ms: u64) {
        let _ = self.tx.send(DiscordCommand::UpdateActivity {
            track,
            is_playing,
            position_ms,
        });
    }

    pub fn clear(&self) {
        let _ = self.tx.send(DiscordCommand::Clear);
    }
}

#[cfg(unix)]
type IpcStream = std::os::unix::net::UnixStream;
#[cfg(windows)]
type IpcStream = std::fs::File;

struct IpcConn {
    stream: IpcStream,
}

impl IpcConn {
    fn write_frame(&mut self, opcode: u32, json: &serde_json::Value) -> std::io::Result<()> {
        let payload = serde_json::to_vec(json)?;
        let len = payload.len() as u32;
        let mut header = [0u8; 8];
        header[0..4].copy_from_slice(&opcode.to_le_bytes());
        header[4..8].copy_from_slice(&len.to_le_bytes());
        self.stream.write_all(&header)?;
        self.stream.write_all(&payload)?;
        self.stream.flush()?;
        Ok(())
    }

    fn read_frame(&mut self) -> std::io::Result<(u32, serde_json::Value)> {
        let mut header = [0u8; 8];
        self.stream.read_exact(&mut header)?;
        let opcode = u32::from_le_bytes([header[0], header[1], header[2], header[3]]);
        let len = u32::from_le_bytes([header[4], header[5], header[6], header[7]]) as usize;
        if len > 1024 * 1024 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "Discord IPC frame too large",
            ));
        }
        let mut buf = vec![0u8; len];
        self.stream.read_exact(&mut buf)?;
        let val = serde_json::from_slice(&buf).unwrap_or(serde_json::Value::Null);
        Ok((opcode, val))
    }
}

#[cfg(unix)]
fn try_open_socket() -> Option<IpcStream> {
    let mut dirs = Vec::new();
    if let Ok(xdg) = std::env::var("XDG_RUNTIME_DIR") {
        dirs.push(std::path::PathBuf::from(&xdg));
        dirs.push(std::path::PathBuf::from(&xdg).join("app/com.discordapp.Discord"));
        dirs.push(std::path::PathBuf::from(&xdg).join("snap.discord"));
    }
    dirs.push(std::path::PathBuf::from("/tmp"));

    for base in dirs {
        for i in 0..10 {
            let p = base.join(format!("discord-ipc-{}", i));
            if p.exists() {
                if let Ok(stream) = std::os::unix::net::UnixStream::connect(&p) {
                    let _ = stream.set_read_timeout(Some(Duration::from_millis(3000)));
                    let _ = stream.set_write_timeout(Some(Duration::from_millis(3000)));
                    return Some(stream);
                }
            }
        }
    }
    None
}

#[cfg(windows)]
fn try_open_socket() -> Option<IpcStream> {
    use std::fs::OpenOptions;
    for i in 0..10 {
        let pipe = format!(r"\\.\pipe\discord-ipc-{}", i);
        if let Ok(file) = OpenOptions::new().read(true).write(true).open(&pipe) {
            return Some(file);
        }
    }
    None
}

fn connect_and_handshake() -> Option<IpcConn> {
    let stream = try_open_socket()?;
    let mut conn = IpcConn { stream };
    let handshake = serde_json::json!({
        "v": 1,
        "client_id": DISCORD_APP_ID,
    });
    if conn.write_frame(0, &handshake).is_err() {
        return None;
    }
    if conn.read_frame().is_err() {
        return None;
    }
    Some(conn)
}

fn truncate_field(s: &str, max_chars: usize) -> String {
    let clean = s.trim();
    if clean.chars().count() < 2 {
        return format!("{} ", clean);
    }
    if clean.chars().count() <= max_chars {
        return clean.to_string();
    }
    let mut out: String = clean.chars().take(max_chars.saturating_sub(1)).collect();
    out.push('…');
    out
}

pub fn build_activity_payload(
    track: &Track,
    is_playing: bool,
    position_ms: u64,
    now_secs: u64,
    pid: u32,
    nonce: u64,
) -> serde_json::Value {
    let details = truncate_field(&track.title, 128);
    let artist = truncate_field(track.artist_name(), 128);
    let state_str = if is_playing {
        artist
    } else {
        truncate_field(&format!("{} (Paused)", track.artist_name()), 128)
    };

    let mut activity = serde_json::Map::new();
    // Type 2 = Listening ("Listening to SoundCloud")
    activity.insert("type".to_string(), serde_json::json!(2));
    activity.insert("details".to_string(), serde_json::json!(details));
    activity.insert("state".to_string(), serde_json::json!(state_str));

    if is_playing && track.duration > 0 {
        let pos_secs = position_ms / 1000;
        let dur_secs = track.duration / 1000;
        let start = now_secs.saturating_sub(pos_secs);
        let end = start.saturating_add(dur_secs.max(pos_secs));
        activity.insert(
            "timestamps".to_string(),
            serde_json::json!({
                "start": start,
                "end": end,
            }),
        );
    }

    if let Some(art) = track.best_artwork_url().or_else(|| track.thumbnail_url()) {
        if art.starts_with("https://") {
            activity.insert(
                "assets".to_string(),
                serde_json::json!({
                    "large_image": art,
                    "large_text": truncate_field(&track.title, 128),
                }),
            );
        }
    }

    if let Some(ref url) = track.permalink_url {
        if url.starts_with("https://") {
            activity.insert(
                "buttons".to_string(),
                serde_json::json!([
                    {
                        "label": "Listen on SoundCloud",
                        "url": url,
                    }
                ]),
            );
        }
    }

    serde_json::json!({
        "cmd": "SET_ACTIVITY",
        "args": {
            "pid": pid,
            "activity": serde_json::Value::Object(activity),
        },
        "nonce": format!("cp-{}", nonce),
    })
}

fn send_set_activity(
    conn: &mut IpcConn,
    track: &Track,
    is_playing: bool,
    position_ms: u64,
    nonce: &mut u64,
) -> std::io::Result<()> {
    *nonce += 1;
    let now_secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let payload = build_activity_payload(
        track,
        is_playing,
        position_ms,
        now_secs,
        std::process::id(),
        *nonce,
    );
    conn.write_frame(1, &payload)?;
    let _ = conn.read_frame();
    Ok(())
}

fn send_clear_activity(conn: &mut IpcConn, nonce: &mut u64) -> std::io::Result<()> {
    *nonce += 1;
    let payload = serde_json::json!({
        "cmd": "SET_ACTIVITY",
        "args": {
            "pid": std::process::id(),
        },
        "nonce": format!("cp-{}", *nonce),
    });
    conn.write_frame(1, &payload)?;
    let _ = conn.read_frame();
    Ok(())
}
