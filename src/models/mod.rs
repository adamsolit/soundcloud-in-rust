pub mod activity;
pub mod comment;
pub mod conversation;
pub mod playlist;
pub mod search;
pub mod track;
pub mod user;

pub use activity::*;
pub use comment::*;
pub use conversation::*;
pub use playlist::*;
pub use search::*;
pub use track::*;
pub use user::*;

/// Deserializes a list while skipping entries that don't match `T`, so one malformed item from the
/// API can't blank a whole page of results.
pub fn lenient_vec<'de, D, T>(deserializer: D) -> Result<Vec<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::de::DeserializeOwned,
{
    let raw: Vec<serde_json::Value> = serde::Deserialize::deserialize(deserializer)?;
    Ok(raw
        .into_iter()
        .filter_map(|v| serde_json::from_value(v).ok())
        .collect())
}
