//! Saves a resolved stream (progressive file or HLS playlist) as one playable audio file.
//!
//! HLS segments are fetched and concatenated natively, so no external tool is needed on any
//! platform. Whatever the server sends is sniffed before it is kept: playlist text or an HTML error
//! page can never end up on disk as a "download".

use anyhow::{Context, Result, bail};
use futures_util::StreamExt;
use reqwest::Client;
use std::path::{Path, PathBuf};
use tokio::io::AsyncWriteExt;
use url::Url;

const PARALLEL_SEGMENTS: usize = 4;
const ATTEMPTS: usize = 3;

#[derive(Debug)]
pub struct DownloadedFile {
    pub path: PathBuf,
    pub size: u64,
}

/// One HTTP resource, or a byte range of one, in playback order.
#[derive(Debug, Clone, PartialEq)]
struct Part {
    url: Url,
    /// `(offset, length)`
    range: Option<(u64, u64)>,
}

#[derive(Debug, PartialEq)]
enum HlsPlaylist {
    Master(Url),
    Media(Vec<Part>),
}

/// Downloads `stream_url` to `<dest_stem>.<ext>`, picking the extension from the actual contents.
pub async fn download_stream(
    http: &Client,
    stream_url: &str,
    dest_stem: &Path,
) -> Result<DownloadedFile> {
    let tmp = dest_stem.with_extension("part");
    let result = write_stream(http, stream_url, &tmp).await;
    let (ext, size) = match result {
        Ok(ok) => ok,
        Err(e) => {
            let _ = tokio::fs::remove_file(&tmp).await;
            return Err(e);
        }
    };
    let path = dest_stem.with_extension(ext);
    if let Err(e) = tokio::fs::rename(&tmp, &path).await {
        let _ = tokio::fs::remove_file(&tmp).await;
        return Err(e).context("Could not save the finished download");
    }
    Ok(DownloadedFile { path, size })
}

async fn write_stream(http: &Client, stream_url: &str, tmp: &Path) -> Result<(&'static str, u64)> {
    let url = Url::parse(stream_url).context("Invalid stream address")?;
    let resp = get(http, &url, None).await?;
    let is_playlist = url.path().ends_with(".m3u8")
        || resp
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v.to_ascii_lowercase().contains("mpegurl"));

    let mut out = Output::create(tmp).await?;
    if is_playlist {
        let base = resp.url().clone();
        let text = resp.text().await.context("Connection lost")?;
        let parts = match parse_playlist(&base, &text)? {
            HlsPlaylist::Media(parts) => parts,
            HlsPlaylist::Master(variant) => {
                let resp = get(http, &variant, None).await?;
                let base = resp.url().clone();
                let text = resp.text().await.context("Connection lost")?;
                match parse_playlist(&base, &text)? {
                    HlsPlaylist::Media(parts) => parts,
                    HlsPlaylist::Master(_) => bail!("Unsupported stream layout"),
                }
            }
        };
        let mut bodies = futures_util::stream::iter(parts)
            .map(|part| fetch_part(http, part))
            .buffered(PARALLEL_SEGMENTS);
        while let Some(body) = bodies.next().await {
            out.write(&body?).await?;
        }
    } else {
        let mut body = resp.bytes_stream();
        while let Some(chunk) = body.next().await {
            out.write(&chunk.context("Connection lost")?).await?;
        }
    }
    out.finish().await
}

/// Temp-file writer that refuses to continue once the leading bytes are clearly not audio.
struct Output {
    file: tokio::fs::File,
    head: Vec<u8>,
    size: u64,
}

const SNIFF_LEN: usize = 189;

impl Output {
    async fn create(path: &Path) -> Result<Self> {
        let file = tokio::fs::File::create(path)
            .await
            .map_err(describe_io_error)?;
        Ok(Self {
            file,
            head: Vec::with_capacity(SNIFF_LEN),
            size: 0,
        })
    }

    async fn write(&mut self, bytes: &[u8]) -> Result<()> {
        if self.head.len() < SNIFF_LEN {
            let take = (SNIFF_LEN - self.head.len()).min(bytes.len());
            self.head.extend_from_slice(&bytes[..take]);
            if self.head.len() == SNIFF_LEN {
                audio_extension(&self.head)?;
            }
        }
        self.file
            .write_all(bytes)
            .await
            .map_err(describe_io_error)?;
        self.size += bytes.len() as u64;
        Ok(())
    }

    async fn finish(mut self) -> Result<(&'static str, u64)> {
        let ext = audio_extension(&self.head)?;
        self.file.flush().await.map_err(describe_io_error)?;
        self.file.sync_all().await.map_err(describe_io_error)?;
        Ok((ext, self.size))
    }
}

fn describe_io_error(e: std::io::Error) -> anyhow::Error {
    if e.kind() == std::io::ErrorKind::StorageFull {
        anyhow::anyhow!("Not enough disk space")
    } else {
        anyhow::Error::new(e).context("Could not write to the downloads folder")
    }
}

/// Identifies the audio container from its first bytes, or fails if this is not audio at all.
fn audio_extension(head: &[u8]) -> Result<&'static str> {
    let ext = match head {
        [_, _, _, _, b'f' | b's', b't', b'y', b'p', ..] => "m4a",
        [b'I', b'D', b'3', ..] => "mp3",
        [b'O', b'g', b'g', b'S', ..] => "ogg",
        [0x1A, 0x45, 0xDF, 0xA3, ..] => "webm",
        [0xFF, b, ..] if b & 0xF6 == 0xF0 => "aac",
        [0xFF, b, ..] if b & 0xE0 == 0xE0 => "mp3",
        [0x47, ..] if head.get(188) == Some(&0x47) => "ts",
        _ => bail!("SoundCloud did not return playable audio for this track"),
    };
    Ok(ext)
}

async fn get(http: &Client, url: &Url, range: Option<(u64, u64)>) -> Result<reqwest::Response> {
    let mut req = http.get(url.clone());
    if let Some((offset, len)) = range {
        req = req.header(
            reqwest::header::RANGE,
            format!("bytes={}-{}", offset, offset + len - 1),
        );
    }
    let resp = req.send().await.context("Could not reach SoundCloud")?;
    if !resp.status().is_success() {
        bail!("SoundCloud refused the download (HTTP {})", resp.status());
    }
    if range.is_some() && resp.status() != reqwest::StatusCode::PARTIAL_CONTENT {
        bail!("The audio server does not support partial downloads");
    }
    Ok(resp)
}

async fn fetch_part(http: &Client, part: Part) -> Result<Vec<u8>> {
    let mut last_err = None;
    for attempt in 0..ATTEMPTS {
        if attempt > 0 {
            tokio::time::sleep(std::time::Duration::from_millis(400 * attempt as u64)).await;
        }
        let body = async {
            let resp = get(http, &part.url, part.range).await?;
            Ok::<_, anyhow::Error>(resp.bytes().await.context("Connection lost")?.to_vec())
        };
        match body.await {
            Ok(bytes) => return Ok(bytes),
            Err(e) => last_err = Some(e),
        }
    }
    Err(last_err.unwrap_or_else(|| anyhow::anyhow!("Download failed")))
}

/// Reads one attribute from an HLS tag, honouring quoted values that contain commas.
fn attribute<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let mut rest = tag.split_once(':')?.1;
    while !rest.is_empty() {
        let (key, after) = rest.split_once('=')?;
        let (value, next) = if let Some(quoted) = after.strip_prefix('"') {
            let (value, tail) = quoted.split_once('"')?;
            (value, tail.strip_prefix(',').unwrap_or(tail))
        } else {
            after.split_once(',').unwrap_or((after, ""))
        };
        if key.trim() == name {
            return Some(value);
        }
        rest = next;
    }
    None
}

/// Parses `<length>[@<offset>]`; without an offset the range continues after the previous one.
fn byte_range(spec: &str, previous_end: u64) -> Result<(u64, u64)> {
    let (len, offset) = match spec.split_once('@') {
        Some((len, offset)) => (len, Some(offset)),
        None => (spec, None),
    };
    let len: u64 = len.trim().parse().context("Malformed audio playlist")?;
    let offset = match offset {
        Some(o) => o.trim().parse().context("Malformed audio playlist")?,
        None => previous_end,
    };
    if len == 0 {
        bail!("Malformed audio playlist");
    }
    Ok((offset, len))
}

fn parse_playlist(base: &Url, text: &str) -> Result<HlsPlaylist> {
    if !text.trim_start().starts_with("#EXTM3U") {
        bail!("SoundCloud did not return a valid audio playlist");
    }
    let resolve = |uri: &str| base.join(uri).context("Malformed audio playlist");

    let mut parts = Vec::new();
    let mut best_variant: Option<(u64, Url)> = None;
    let mut variant_bandwidth = None;
    let mut pending_range = None;
    let mut range_end = 0;
    let mut ended = false;

    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        if line.starts_with("#EXT-X-STREAM-INF") {
            variant_bandwidth = Some(
                attribute(line, "BANDWIDTH")
                    .and_then(|b| b.parse().ok())
                    .unwrap_or(0),
            );
        } else if line.starts_with("#EXT-X-KEY") {
            if attribute(line, "METHOD") != Some("NONE") {
                bail!("This track is copy-protected and can't be downloaded");
            }
        } else if line.starts_with("#EXT-X-MAP") {
            let uri = attribute(line, "URI").context("Malformed audio playlist")?;
            let range = attribute(line, "BYTERANGE")
                .map(|spec| byte_range(spec, 0))
                .transpose()?;
            parts.push(Part {
                url: resolve(uri)?,
                range,
            });
        } else if let Some(spec) = line.strip_prefix("#EXT-X-BYTERANGE:") {
            pending_range = Some(byte_range(spec, range_end)?);
        } else if line == "#EXT-X-ENDLIST" {
            ended = true;
        } else if !line.starts_with('#') {
            let url = resolve(line)?;
            if let Some(bandwidth) = variant_bandwidth.take() {
                if best_variant.as_ref().is_none_or(|(b, _)| bandwidth > *b) {
                    best_variant = Some((bandwidth, url));
                }
                continue;
            }
            let range = pending_range.take();
            if let Some((offset, len)) = range {
                range_end = offset + len;
            }
            parts.push(Part { url, range });
        }
    }

    if let Some((_, url)) = best_variant {
        return Ok(HlsPlaylist::Master(url));
    }
    if parts.is_empty() {
        bail!("The audio playlist is empty");
    }
    if !ended {
        bail!("Live streams can't be downloaded");
    }
    Ok(HlsPlaylist::Media(parts))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::sync::Arc;
    use tokio::io::AsyncReadExt;

    fn base() -> Url {
        Url::parse("https://cdn.test/a/b/list.m3u8?sig=1").unwrap()
    }

    fn part(url: &str, range: Option<(u64, u64)>) -> Part {
        Part {
            url: Url::parse(url).unwrap(),
            range,
        }
    }

    #[test]
    fn parses_fragmented_mp4_playlist_in_order() {
        let text = "#EXTM3U\n#EXT-X-MAP:URI=\"init.mp4?a=1,2\"\n#EXTINF:5,\nseg0.m4s\n\
                    #EXTINF:5,\n/root/seg1.m4s\n#EXT-X-ENDLIST\n";
        assert_eq!(
            parse_playlist(&base(), text).unwrap(),
            HlsPlaylist::Media(vec![
                part("https://cdn.test/a/b/init.mp4?a=1,2", None),
                part("https://cdn.test/a/b/seg0.m4s", None),
                part("https://cdn.test/root/seg1.m4s", None),
            ])
        );
    }

    #[test]
    fn parses_byte_ranges_with_implicit_offsets() {
        let text = "#EXTM3U\n#EXT-X-MAP:URI=\"f.mp4\",BYTERANGE=\"100@0\"\n\
                    #EXT-X-BYTERANGE:50@100\nf.mp4\n#EXT-X-BYTERANGE:70\nf.mp4\n#EXT-X-ENDLIST\n";
        let url = "https://cdn.test/a/b/f.mp4";
        assert_eq!(
            parse_playlist(&base(), text).unwrap(),
            HlsPlaylist::Media(vec![
                part(url, Some((0, 100))),
                part(url, Some((100, 50))),
                part(url, Some((150, 70))),
            ])
        );
    }

    #[test]
    fn picks_the_best_variant() {
        let text = "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=64000\nlow.m3u8\n\
                    #EXT-X-STREAM-INF:BANDWIDTH=160000,CODECS=\"mp4a.40.2\"\nhigh.m3u8\n";
        assert_eq!(
            parse_playlist(&base(), text).unwrap(),
            HlsPlaylist::Master(Url::parse("https://cdn.test/a/b/high.m3u8").unwrap())
        );
    }

    #[test]
    fn refuses_protected_live_and_bogus_playlists() {
        let err = |t: &str| parse_playlist(&base(), t).unwrap_err().to_string();
        assert!(
            err("#EXTM3U\n#EXT-X-KEY:METHOD=SAMPLE-AES,URI=\"k\"\ns.ts\n#EXT-X-ENDLIST")
                .contains("copy-protected")
        );
        assert!(err("#EXTM3U\n#EXTINF:5,\ns.ts\n").contains("Live"));
        assert!(err("<html>").contains("valid audio playlist"));
    }

    #[test]
    fn only_accepts_real_audio() {
        assert_eq!(audio_extension(b"\0\0\0\x18ftypiso5").unwrap(), "m4a");
        assert_eq!(audio_extension(b"ID3\x04").unwrap(), "mp3");
        assert_eq!(audio_extension(&[0xFF, 0xFB, 0x90]).unwrap(), "mp3");
        assert_eq!(audio_extension(&[0xFF, 0xF1, 0x50]).unwrap(), "aac");
        assert!(audio_extension(b"#EXTM3U\n#EXT-X-VERSION:3").is_err());
        assert!(audio_extension(b"<!DOCTYPE html>").is_err());
        assert!(audio_extension(b"").is_err());
    }

    /// Minimal HTTP/1.1 file server so the whole path runs offline.
    async fn serve(files: HashMap<&'static str, Vec<u8>>) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let files = Arc::new(files);
        tokio::spawn(async move {
            while let Ok((mut sock, _)) = listener.accept().await {
                let files = Arc::clone(&files);
                tokio::spawn(async move {
                    let mut buf = vec![0u8; 4096];
                    let n = sock.read(&mut buf).await.unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..n]).to_string();
                    let path = req.split_whitespace().nth(1).unwrap_or("/").to_string();
                    let (status, body) = match files.get(path.as_str()) {
                        Some(b) => ("200 OK", b.clone()),
                        None => ("404 Not Found", Vec::new()),
                    };
                    let head = format!(
                        "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = sock.write_all(head.as_bytes()).await;
                    let _ = sock.write_all(&body).await;
                });
            }
        });
        format!("http://{addr}")
    }

    fn temp_dir() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("cloudpulse_dl_{}", fastrand::u64(..)));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[tokio::test]
    async fn hls_download_joins_segments_and_never_keeps_the_playlist() {
        let playlist =
            "#EXTM3U\n#EXT-X-MAP:URI=\"init\"\n#EXTINF:1,\ns0\n#EXTINF:1,\ns1\n#EXT-X-ENDLIST\n";
        let init = [b"\0\0\0\x18ftypiso5".as_slice(), &[0; 200]].concat();
        let server = serve(HashMap::from([
            ("/a.m3u8", playlist.as_bytes().to_vec()),
            ("/init", init.clone()),
            ("/s0", b"AAAA".to_vec()),
            ("/s1", b"BBBB".to_vec()),
        ]))
        .await;
        let dir = temp_dir();
        let got = download_stream(&Client::new(), &format!("{server}/a.m3u8"), &dir.join("7"))
            .await
            .unwrap();
        assert_eq!(got.path, dir.join("7.m4a"));
        let saved = std::fs::read(&got.path).unwrap();
        assert_eq!(saved, [init.as_slice(), b"AAAA", b"BBBB"].concat());
        assert_eq!(got.size, saved.len() as u64);
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[tokio::test]
    async fn failed_downloads_report_an_error_and_leave_nothing_behind() {
        let server = serve(HashMap::from([
            (
                "/missing.m3u8",
                b"#EXTM3U\n#EXTINF:1,\nnope\n#EXT-X-ENDLIST\n".to_vec(),
            ),
            ("/page", b"<!DOCTYPE html><html></html>".to_vec()),
        ]))
        .await;
        let dir = temp_dir();
        for path in ["/missing.m3u8", "/page", "/404"] {
            let res =
                download_stream(&Client::new(), &format!("{server}{path}"), &dir.join("7")).await;
            assert!(res.is_err(), "{path} must fail");
        }
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
