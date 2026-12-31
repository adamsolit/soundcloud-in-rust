use super::track::Track;
use super::user::UserProfile;
use serde::{Deserialize, Serialize};

fn default_playlist_title() -> String {
    "SoundCloud Playlist".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Playlist {
    pub id: u64,
    #[serde(default = "default_playlist_title")]
    pub title: String,
    pub description: Option<String>,
    pub duration: Option<u64>,
    pub track_count: Option<u64>,
    pub artwork_url: Option<String>,
    pub permalink_url: Option<String>,
    #[serde(default)]
    pub is_public: Option<bool>,
    #[serde(default)]
    pub user_id: Option<u64>,
    pub user: Option<UserProfile>,
    #[serde(default)]
    pub tracks: Vec<Track>,
    pub created_at: Option<String>,
    pub release_date: Option<String>,
    #[serde(default)]
    pub likes_count: Option<u64>,
}

impl Playlist {
    /// The playlist's own artwork, else the first picture among its tracks, else its author's. Sized
    /// like track covers, since SoundCloud links to a 100px version that looks blurry.
    pub fn cover_url(&self) -> Option<String> {
        let tracks = self.tracks.iter().flat_map(|track| {
            let avatar = track.user.as_ref().and_then(|u| u.avatar_url.as_deref());
            [track.artwork_url.as_deref(), avatar]
        });
        let author = self.user.as_ref().and_then(|u| u.avatar_url.as_deref());
        std::iter::once(self.artwork_url.as_deref())
            .chain(tracks)
            .chain([author])
            .flatten()
            .map(str::trim)
            .find(|url| !url.is_empty() && *url != "null")
            .map(|url| url.replace("-large.", "-t300x300."))
    }

    /// The cover at full size, unless it is only a stand-in.
    pub fn large_cover_url(&self) -> Option<String> {
        self.cover_url()
            .filter(|url| !url.contains("/images/default_avatar"))
            .map(|url| url.replace("-t300x300.", "-t500x500."))
    }

    pub fn author_name(&self) -> &str {
        self.user
            .as_ref()
            .map(|u| u.username.as_str())
            .unwrap_or("SoundCloud Creator")
    }

    pub fn owner_id(&self) -> Option<u64> {
        self.user.as_ref().map(|u| u.id).or(self.user_id)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreatePlaylistPayload {
    pub title: String,
    pub description: Option<String>,
    pub sharing: String, // "public" or "private"
    #[serde(default)]
    pub tracks: Vec<u64>,
}
