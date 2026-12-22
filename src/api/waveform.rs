use reqwest::Client;
use serde::Deserialize;
use tracing::debug;

#[derive(Debug, Deserialize)]
struct WaveformResponse {
    samples: Vec<i32>,
    #[serde(default)]
    height: Option<i32>,
}

/// Point count of the placeholder shown until (or instead of) the real waveform.
pub const SYNTHETIC_POINTS: usize = 140;

/// Fetches a track's real waveform. Returns `None` on any failure so callers never store a
/// placeholder as if it were real data.
pub async fn fetch_waveform_samples(http: &Client, waveform_url: &str) -> Option<Vec<f32>> {
    let json_url = waveform_url.replace(".png", ".json");
    let resp = http.get(&json_url).send().await.ok()?;
    let data: WaveformResponse = resp.error_for_status().ok()?.json().await.ok()?;
    let peak = *data.samples.iter().max()?;
    let max = data.height.filter(|h| *h > 0).unwrap_or(peak).max(1) as f32;
    debug!("Parsed {} real waveform points", data.samples.len());
    Some(
        data.samples
            .iter()
            .map(|&s| (s as f32 / max).clamp(0.02, 1.0))
            .collect(),
    )
}

pub fn generate_synthetic_waveform(track_id: u64, points: usize) -> Vec<f32> {
    let mut samples = Vec::with_capacity(points);
    let seed = track_id as f32;
    for i in 0..points {
        let phase = i as f32 / points as f32;
        let envelope = (std::f32::consts::PI * phase).sin().powf(0.85);
        let detail1 = ((phase * 42.0 + seed * 0.13).sin() * 0.25).abs();
        let detail2 = ((phase * 115.0 + seed * 0.77).cos() * 0.15).abs();
        let base = 0.15 + 0.65 * envelope * (0.6 + detail1 + detail2);
        samples.push(base.clamp(0.08, 1.0));
    }
    samples
}
