//! Browse module for album, artist, and playlist details.

pub mod album_profile;
pub mod artist_spotlight;
pub mod detail_stage;
pub mod playlist_collection;

use {
    async_channel::Sender,
    libadwaita::gio::spawn_blocking,
    qobuz_api::api::{
        content::records::{Album, Artist, Playlist, Track},
        service_state::QobuzApiService,
    },
};

use crate::api_service::ApiServiceHandle;

/// Events sent from background browse operations to the GUI thread.
#[derive(Clone, Debug)]
pub enum BrowseEvent {
    /// Album metadata loaded; UI can show the page immediately.
    AlbumMeta {
        /// The album metadata.
        album: Album,
    },
    /// Album tracks loaded; UI should populate the track list and wire downloads.
    AlbumTracks {
        /// The album (same as in `AlbumMeta`).
        album: Album,
        /// Track listings for the album.
        tracks: Vec<Track>,
    },
    /// Artist detail loaded with album catalog.
    Artist {
        /// The artist.
        artist: Artist,
        /// Albums from the artist catalog.
        albums: Vec<Album>,
    },
    /// Playlist detail loaded.
    Playlist {
        /// The playlist.
        playlist: Playlist,
    },
    /// Browse request failed.
    Error {
        /// Description of what was being browsed.
        context: String,
        /// Error description.
        error: String,
    },
}

/// Sends a browse event over the channel and logs a warning on failure.
fn send_event(sender: &Sender<BrowseEvent>, event: BrowseEvent) {
    if let Err(e) = sender.send_blocking(event) {
        eprintln!("ERROR: Failed to send browse event error={e}");
    }
}

/// Loads album details in two phases: metadata first, then tracks.
///
/// Phase 1 sends `BrowseEvent::AlbumMeta` immediately after fetching the album
/// metadata, so the UI can show the album page without waiting for tracks.
/// Phase 2 sends `BrowseEvent::AlbumTracks` after all track details are fetched.
///
/// # Arguments
///
/// * `api_service` - Handle to the API service actor
/// * `album_id` - Album ID to fetch
/// * `sender` - Channel to send events on
pub fn browse_album(api_service: ApiServiceHandle, album_id: String, sender: Sender<BrowseEvent>) {
    drop(spawn_blocking(move || {
        drop(api_service.run(move |api| load_album(api, &album_id, &sender)));
    }));
}

/// Loads artist details and their album catalog.
///
/// Fetches artist metadata via `get_artist` and album catalog via `get_release_list`.
/// Both requests are made within the same `run` closure.
///
/// # Arguments
///
/// * `api_service` - Handle to the API service actor
/// * `artist_id` - Artist ID to fetch
/// * `sender` - Channel to send events on
pub fn browse_artist(api_service: ApiServiceHandle, artist_id: i32, sender: Sender<BrowseEvent>) {
    drop(spawn_blocking(move || {
        drop(api_service.run(move |api| load_artist(api, artist_id, &sender)));
    }));
}

/// Loads playlist details including all tracks.
///
/// Playlists from the API include tracks in the same response when `extra="tracks"` is passed,
/// so this is a single-phase fetch.
///
/// # Arguments
///
/// * `api_service` - Handle to the API service actor
/// * `playlist_id` - Playlist ID to fetch
/// * `sender` - Channel to send events on
pub fn browse_playlist(
    api_service: ApiServiceHandle,
    playlist_id: String,
    sender: Sender<BrowseEvent>,
) {
    drop(spawn_blocking(move || {
        drop(api_service.run(move |api| load_playlist(api, &playlist_id, &sender)));
    }));
}

/// Fetches full track records for the given track IDs, skipping failures.
fn fetch_album_tracks(api: &QobuzApiService, track_ids: &[i32]) -> Vec<Track> {
    track_ids
        .iter()
        .filter_map(|&track_id| match api.get_track(track_id) {
            Ok(track) => Some(track),
            Err(e) => {
                eprintln!("ERROR: Failed to fetch album track track_id={track_id} error={e}");
                None
            }
        })
        .collect()
}

/// Loads an album and its tracks, sending meta then tracks events.
fn load_album(api: &QobuzApiService, album_id: &str, sender: &Sender<BrowseEvent>) {
    let album = match api.get_album(album_id, Some("track_ids")) {
        Ok(album) => album,
        Err(e) => {
            eprintln!("ERROR: Failed to browse album album_id={album_id} error={e}");
            send_event(
                sender,
                BrowseEvent::Error {
                    context: format!("Loading album {album_id}"),
                    error: format!("{e}"),
                },
            );
            return;
        }
    };

    let track_ids = album.track_ids.clone().unwrap_or_default();

    println!("Album metadata loaded album_id={album_id}");
    send_event(
        sender,
        BrowseEvent::AlbumMeta {
            album: album.clone(),
        },
    );

    let tracks = fetch_album_tracks(api, &track_ids);

    println!(
        "Album tracks loaded album_id={album_id} track_count={}",
        tracks.len()
    );
    send_event(sender, BrowseEvent::AlbumTracks { album, tracks });
}

/// Loads an artist and their album catalog, sending one event.
fn load_artist(api: &QobuzApiService, artist_id: i32, sender: &Sender<BrowseEvent>) {
    let artist = match api.get_artist(artist_id, None) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("ERROR: Failed to browse artist artist_id={artist_id} error={e}");
            send_event(
                sender,
                BrowseEvent::Error {
                    context: format!("Loading artist {artist_id}"),
                    error: format!("{e}"),
                },
            );
            return;
        }
    };

    let mut albums = match api.get_release_list(artist_id, Some(50), None) {
        Ok(releases) => releases
            .items
            .unwrap_or_default()
            .into_iter()
            .map(|a| *a)
            .collect::<Vec<_>>(),
        Err(e) => {
            eprintln!("ERROR: Failed to fetch artist releases artist_id={artist_id} error={e}");
            Vec::new()
        }
    };
    albums.sort_by(|a, b| {
        let date_a = a.release_date_original.as_deref().unwrap_or("");
        let date_b = b.release_date_original.as_deref().unwrap_or("");
        date_b.cmp(date_a)
    });

    println!(
        "Artist detail loaded artist_id={artist_id} album_count={}",
        albums.len()
    );
    send_event(sender, BrowseEvent::Artist { artist, albums });
}

/// Loads a playlist, sending one event.
fn load_playlist(api: &QobuzApiService, playlist_id: &str, sender: &Sender<BrowseEvent>) {
    let playlist = match api.get_playlist(playlist_id, Some("tracks")) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("ERROR: Failed to browse playlist playlist_id={playlist_id} error={e}");
            send_event(
                sender,
                BrowseEvent::Error {
                    context: format!("Loading playlist {playlist_id}"),
                    error: format!("{e}"),
                },
            );
            return;
        }
    };

    println!("Playlist loaded playlist_id={playlist_id}");
    send_event(sender, BrowseEvent::Playlist { playlist });
}
