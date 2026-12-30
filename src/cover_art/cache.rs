//! Cover art texture cache with on-demand loading.

use std::{
    collections::HashMap,
    sync::{Mutex, OnceLock, PoisonError},
};

use {
    async_channel::Sender,
    libadwaita::{gio::spawn_blocking, gtk::gdk::Texture},
};

use crate::cover_art::{bytes_to_texture, fetch_image_bytes};

/// Process-wide texture cache shared by every `CoverArtCache`; the
/// application has a single window, so one cache backs all views.
static TEXTURES: OnceLock<Mutex<HashMap<String, Option<Texture>>>> = OnceLock::new();

/// In-memory cache of cover art textures keyed by URL.
#[derive(Clone, Copy, Debug)]
pub struct CoverArtCache {
    /// Cached textures mapped by URL.
    textures: &'static Mutex<HashMap<String, Option<Texture>>>,
}

impl CoverArtCache {
    /// Creates a new empty cache.
    #[must_use]
    pub fn new() -> Self {
        Self {
            textures: TEXTURES.get_or_init(|| Mutex::new(HashMap::new())),
        }
    }

    /// Returns a cached texture if available.
    pub fn get(&self, url: &str) -> Option<Texture> {
        let textures = self.textures.lock().unwrap_or_else(PoisonError::into_inner);
        match textures.get(url) {
            Some(Some(texture)) => Some(texture.clone()),
            _ => None,
        }
    }

    /// Starts loading a cover art image in the background.
    ///
    /// If the URL is already cached or currently loading, this is a no-op.
    /// On completion, the result is sent via `sender` as `(url, Option<Texture>)`.
    pub fn start_load(&self, url: String, sender: Sender<(String, Option<Texture>)>) {
        let mut textures = self.textures.lock().unwrap_or_else(PoisonError::into_inner);
        if textures.contains_key(&url) {
            return;
        }
        drop(textures.insert(url.clone(), None));
        drop(textures);

        let textures = self.textures;
        drop(spawn_blocking(move || {
            load_and_cache_texture(url, &sender, textures);
        }));
    }
}

impl Default for CoverArtCache {
    fn default() -> Self {
        Self::new()
    }
}

/// Loads and caches a cover art texture, then sends the result via the channel.
fn load_and_cache_texture(
    url: String,
    sender: &Sender<(String, Option<Texture>)>,
    textures: &'static Mutex<HashMap<String, Option<Texture>>>,
) {
    let texture = fetch_texture(&url);
    drop(
        textures
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(url.clone(), texture.clone()),
    );
    if let Err(err) = sender.send_blocking((url, texture)) {
        eprintln!("ERROR: Failed to send cover art result error={err}");
    }
}

/// Fetches an image from a URL and converts it to a GDK texture.
fn fetch_texture(url: &str) -> Option<Texture> {
    let bytes = fetch_image_bytes(url)?;
    bytes_to_texture(bytes)
}
