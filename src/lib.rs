#![allow(dead_code)]

pub mod api;
pub mod app;
pub mod audio;
pub mod crash;
pub mod db;
pub mod discord_rpc;
pub mod fonts;
pub mod keyring;
pub mod models;
pub mod mpris;
pub mod paths;
pub mod playback;
#[cfg(target_os = "linux")]
pub mod tray;
pub mod ui;
pub mod updates;
pub mod url_handler;
