//! Cover art module.

pub mod cache;

use {
    libadwaita::{glib::Bytes, gtk::gdk::Texture},
    reqwest::get,
    tokio::runtime::Runtime,
};

/// Converts raw image bytes into a GDK texture.
#[must_use]
pub fn bytes_to_texture(bytes: Vec<u8>) -> Option<Texture> {
    match Texture::from_bytes(&Bytes::from_owned(bytes)) {
        Ok(texture) => Some(texture),
        Err(e) => {
            eprintln!("ERROR: Failed to convert bytes to texture error={e}");
            None
        }
    }
}

/// Fetches image bytes from a URL using a tokio runtime.
#[must_use]
pub fn fetch_image_bytes(url: &str) -> Option<Vec<u8>> {
    if url.is_empty() || !url.starts_with("http") {
        return None;
    }
    let rt = match Runtime::new() {
        Ok(rt) => rt,
        Err(e) => {
            eprintln!("ERROR: Failed to create tokio runtime for cover fetch error={e} url={url}");
            return None;
        }
    };
    rt.block_on(async {
        let response = match get(url).await {
            Ok(r) => r,
            Err(e) => {
                eprintln!("ERROR: Failed to fetch image error={e} url={url}");
                return None;
            }
        };
        match response.bytes().await {
            Ok(b) => Some(b.to_vec()),
            Err(e) => {
                eprintln!("ERROR: Failed to read image bytes error={e} url={url}");
                None
            }
        }
    })
}
