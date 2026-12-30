use gdk4 as gdk;
use gtk::prelude::*;
use gtk4 as gtk;
use libadwaita as adw;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::LazyLock;
use tracing::debug;

use crate::ui::icons::{self, Icon};

static HTTP_CLIENT: LazyLock<reqwest::Client> = LazyLock::new(|| {
    reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(10))
        .pool_max_idle_per_host(10)
        .build()
        .unwrap_or_default()
});

/// Decoded artwork kept in memory. One 500x500 cover is about 1 MB, a list thumbnail 40 KB.
const MAX_MEMORY_BYTES: usize = 48 * 1024 * 1024;
/// Artwork kept on disk between launches.
const MAX_DISK_BYTES: u64 = 200 * 1024 * 1024;

/// Least-recently-used texture cache bounded by decoded size.
#[derive(Default)]
struct TextureCache {
    map: HashMap<String, (gdk::Texture, u64)>,
    clock: u64,
    bytes: usize,
}

fn texture_bytes(texture: &gdk::Texture) -> usize {
    texture.width().max(0) as usize * texture.height().max(0) as usize * 4
}

impl TextureCache {
    fn get(&mut self, key: &str) -> Option<gdk::Texture> {
        self.clock += 1;
        let (texture, used) = self.map.get_mut(key)?;
        *used = self.clock;
        Some(texture.clone())
    }

    fn insert(&mut self, key: String, texture: gdk::Texture) {
        self.clock += 1;
        self.bytes += texture_bytes(&texture);
        if let Some((old, _)) = self.map.insert(key, (texture, self.clock)) {
            self.bytes -= texture_bytes(&old);
        }
        while self.bytes > MAX_MEMORY_BYTES && self.map.len() > 1 {
            let Some(oldest) = self
                .map
                .iter()
                .min_by_key(|(_, (_, used))| *used)
                .map(|(key, _)| key.clone())
            else {
                break;
            };
            if let Some((old, _)) = self.map.remove(&oldest) {
                self.bytes -= texture_bytes(&old);
            }
        }
    }
}

thread_local! {
    static MEM_CACHE: RefCell<TextureCache> = RefCell::new(TextureCache::default());
    /// Newest load per widget address, so a slow earlier image can't replace a later one.
    static ACTIVE_LOADS: RefCell<HashMap<usize, u64>> = RefCell::new(HashMap::new());
    static NEXT_LOAD: Cell<u64> = const { Cell::new(0) };
}

pub fn get_cache_dir() -> PathBuf {
    let dir = crate::paths::cache_dir().join("artwork");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

/// Deletes the least recently written artwork once the cache exceeds its limit. Blocking.
pub fn prune_disk_cache() {
    let Ok(entries) = std::fs::read_dir(get_cache_dir()) else {
        return;
    };
    let mut files: Vec<_> = entries
        .flatten()
        .filter_map(|e| {
            let meta = e.metadata().ok().filter(|m| m.is_file())?;
            Some((meta.modified().ok()?, meta.len(), e.path()))
        })
        .collect();
    let mut total: u64 = files.iter().map(|(_, len, _)| len).sum();
    files.sort_by_key(|(modified, _, _)| *modified);
    for (_, len, path) in files {
        if total <= MAX_DISK_BYTES {
            break;
        }
        if std::fs::remove_file(path).is_ok() {
            total -= len;
        }
    }
}

fn hash_url(url: &str) -> String {
    let mut h = 0xcbf29ce484222325u64;
    for b in url.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("{:016x}", h)
}

/// Loads an image from disk or the network, decoding it off the UI thread.
async fn fetch_texture(url: &str) -> Option<gdk::Texture> {
    let ext = if url.contains(".png") { "png" } else { "jpg" };
    let path = get_cache_dir().join(format!("{}.{}", hash_url(url), ext));

    let cached_path = path.clone();
    let from_disk = tokio::task::spawn_blocking(move || {
        let bytes = std::fs::read(cached_path).ok()?;
        gdk::Texture::from_bytes(&glib::Bytes::from_owned(bytes)).ok()
    })
    .await
    .ok()
    .flatten();
    if from_disk.is_some() {
        return from_disk;
    }

    let resp = HTTP_CLIENT.get(url).send().await;
    let bytes = match resp.and_then(|r| r.error_for_status()) {
        Ok(resp) => resp.bytes().await.ok()?,
        Err(e) => {
            debug!("Artwork download failed: {}", e.without_url());
            return None;
        }
    };
    tokio::task::spawn_blocking(move || {
        let texture = gdk::Texture::from_bytes(&glib::Bytes::from_owned(bytes.clone())).ok()?;
        // Only cache what decoded, so an error page is never stored as artwork
        let _ = crate::paths::write_atomic(&path, &bytes, false);
        Some(texture)
    })
    .await
    .ok()
    .flatten()
}

/// SoundCloud's stand-in for a missing picture is a bright white silhouette, which glares on a black
/// interface. Our own placeholder fits better.
pub fn is_real(url: &str) -> bool {
    !url.trim().is_empty() && !url.contains("/images/default_avatar")
}

/// Shows `url` in `widget` via `apply`; `None` means "show the fallback".
fn load<W: IsA<gtk::Widget>>(
    widget: &W,
    url: Option<&str>,
    apply: impl Fn(&W, Option<&gdk::Texture>) + 'static,
) {
    let key = widget.as_ptr() as usize;
    let request = NEXT_LOAD.get() + 1;
    NEXT_LOAD.set(request);
    ACTIVE_LOADS.with_borrow_mut(|loads| loads.remove(&key));

    let Some(url) = url.filter(|url| is_real(url)) else {
        apply(widget, None);
        return;
    };
    if let Some(texture) = MEM_CACHE.with_borrow_mut(|cache| cache.get(url)) {
        apply(widget, Some(&texture));
        return;
    }
    apply(widget, None);

    ACTIVE_LOADS.with_borrow_mut(|loads| loads.insert(key, request));
    let weak = widget.downgrade();
    let url = url.to_string();
    glib::spawn_future_local(async move {
        let texture = fetch_texture(&url).await;
        if let Some(ref texture) = texture {
            MEM_CACHE.with_borrow_mut(|cache| cache.insert(url, texture.clone()));
        }
        let is_latest = ACTIVE_LOADS.with_borrow_mut(|loads| {
            let latest = loads.get(&key) == Some(&request);
            if latest {
                loads.remove(&key);
            }
            latest
        });
        if is_latest
            && let Some(widget) = weak.upgrade()
            && texture.is_some()
        {
            apply(&widget, texture.as_ref());
        }
    });
}

/// Loads artwork asynchronously into an `adw::Avatar` (strict fixed-size circle).
pub fn load_into_avatar(avatar: &adw::Avatar, url: Option<&str>) {
    load(avatar, url, |avatar, texture| match texture {
        Some(texture) => avatar.set_custom_image(Some(texture)),
        None => avatar.set_custom_image(Some(&icons::paintable(Icon::Avatar, false))),
    });
}

/// What an image shows until its artwork arrives.
#[derive(Clone, Copy)]
pub enum Fallback {
    /// An icon from the computer's icon theme.
    Named(&'static str),
    Own(Icon),
}

impl From<&'static str> for Fallback {
    fn from(name: &'static str) -> Self {
        Self::Named(name)
    }
}

impl From<Icon> for Fallback {
    fn from(icon: Icon) -> Self {
        Self::Own(icon)
    }
}

/// Loads artwork asynchronously into a `gtk::Image`, showing `fallback` until it arrives.
pub fn load_into_image(image: &gtk::Image, url: Option<&str>, fallback: impl Into<Fallback>) {
    let fallback = fallback.into();
    image.set_overflow(gtk::Overflow::Hidden); // Clips artwork to the CSS corner radius
    load(image, url, move |image, texture| match texture {
        Some(texture) => {
            image.remove_css_class("artwork-placeholder");
            image.set_paintable(Some(texture));
        }
        None => {
            image.add_css_class("artwork-placeholder");
            match fallback {
                Fallback::Named(name) => image.set_icon_name(Some(name)),
                Fallback::Own(icon) => icons::set_on_image(image, icon, false),
            }
        }
    });
}

/// Loads artwork asynchronously into a `gtk::Picture`, which stays transparent until it arrives.
pub fn load_into_picture(picture: &gtk::Picture, url: Option<&str>) {
    load(picture, url, |picture, texture| {
        picture.set_paintable(texture);
    });
}
