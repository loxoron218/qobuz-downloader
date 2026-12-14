//! Search query logic for catalog search with scope support.

use std::{
    fmt::{Debug, Formatter, Result},
    result::Result as StdResult,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicU64, Ordering::Relaxed},
    },
};

use {
    async_channel::Sender,
    libadwaita::gio::spawn_blocking,
    qobuz_api::{
        api::{content::records::SearchResult, service_state::QobuzApiService},
        errors::QobuzApiError,
    },
};

use crate::search::query::{
    SearchEvent::{Error, Results},
    SearchScope::{Albums, All, Artists, Playlists, Tracks},
};

/// Manages search queries and dispatches results to the GUI thread.
#[derive(Clone)]
pub struct SearchController {
    /// Shared API client.
    api_service: Arc<Mutex<QobuzApiService>>,
    /// Monotonic counter for discarding stale results.
    query_counter: Arc<AtomicU64>,
}

impl SearchController {
    /// Creates a new search controller.
    pub fn new(api_service: Arc<Mutex<QobuzApiService>>) -> Self {
        Self {
            api_service,
            query_counter: Arc::new(AtomicU64::new(0)),
        }
    }

    /// Submits a scoped search query.
    pub fn search_scoped(&self, query: &str, scope: SearchScope, sender: Sender<SearchEvent>) {
        if query.trim().is_empty() {
            return;
        }

        let query_id = self.query_counter.fetch_add(1, Relaxed);
        let current_counter = Arc::clone(&self.query_counter);
        let api_service = Arc::clone(&self.api_service);
        let query = query.to_string();

        drop(spawn_blocking(move || {
            execute_search_scoped(
                query,
                scope,
                query_id,
                &current_counter,
                &api_service,
                &sender,
            );
        }));
    }
}

impl Debug for SearchController {
    fn fmt(&self, f: &mut Formatter<'_>) -> Result {
        f.debug_struct("SearchController")
            .field("query_counter", &self.query_counter)
            .finish_non_exhaustive()
    }
}

/// Events sent from background search to the GUI thread.
#[derive(Clone, Debug)]
pub enum SearchEvent {
    /// Search failed.
    Error {
        /// Error description.
        error: String,
    },
    /// Search completed successfully.
    Results {
        /// The original query string.
        query: String,
        /// The search results.
        result: SearchResult,
    },
}

/// Search scope for filtering results by content type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SearchScope {
    /// Search across all content types.
    All,
    /// Search only albums.
    Albums,
    /// Search only tracks.
    Tracks,
    /// Search only artists.
    Artists,
    /// Search only playlists.
    Playlists,
}

impl SearchScope {
    /// Converts a u32 index to a `SearchScope`.
    #[must_use]
    pub const fn from_u32(v: u32) -> Self {
        match v {
            1 => Self::Albums,
            2 => Self::Tracks,
            3 => Self::Artists,
            4 => Self::Playlists,
            _ => Self::All,
        }
    }

    /// Converts this `SearchScope` to a u32 index for the dropdown.
    #[must_use]
    pub const fn to_u32(self) -> u32 {
        match self {
            Self::All => 0,
            Self::Albums => 1,
            Self::Tracks => 2,
            Self::Artists => 3,
            Self::Playlists => 4,
        }
    }
}

/// Executes a scoped search query on a background thread.
fn execute_search_scoped(
    query: String,
    scope: SearchScope,
    query_id: u64,
    current_counter: &Arc<AtomicU64>,
    api_service: &Arc<Mutex<QobuzApiService>>,
    sender: &Sender<SearchEvent>,
) {
    let result = match scope {
        All => api_service
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .search_catalog(&query, Some(20), None),
        Albums => {
            let albums = api_service
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .search_albums(&query, Some(20), None);
            albums.map(|a| SearchResult {
                albums: Some(a),
                artists: None,
                tracks: None,
                playlists: None,
            })
        }
        Tracks => {
            let tracks = api_service
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .search_tracks(&query, Some(20), None);
            tracks.map(|t| SearchResult {
                albums: None,
                artists: None,
                tracks: Some(t),
                playlists: None,
            })
        }
        Artists => {
            let artists = api_service
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .search_artists(&query, Some(20), None);
            artists.map(|a| SearchResult {
                albums: None,
                artists: Some(a),
                tracks: None,
                playlists: None,
            })
        }
        Playlists => {
            let playlists = api_service
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .search_playlists(&query, Some(20), None);
            playlists.map(|p| SearchResult {
                albums: None,
                artists: None,
                tracks: None,
                playlists: Some(p),
            })
        }
    };

    if is_stale_query(current_counter, query_id, &query) {
        return;
    }

    let event = search_result_to_event(result, query);

    if let Err(err) = sender.send_blocking(event) {
        eprintln!("ERROR: Failed to send search event error={err}");
    }
}

/// Checks if the current search query is stale.
fn is_stale_query(counter: &Arc<AtomicU64>, query_id: u64, query: &str) -> bool {
    let stale = counter.load(Relaxed) != query_id.saturating_add(1);
    if stale {
        println!("Discarding stale search result query={query}");
    }
    stale
}

/// Converts a search result into a `SearchEvent`.
fn search_result_to_event(
    result: StdResult<SearchResult, QobuzApiError>,
    query: String,
) -> SearchEvent {
    match result {
        Ok(result) => {
            println!("Search completed query={query}");
            Results { query, result }
        }
        Err(err) => {
            eprintln!("ERROR: Search failed error={err} query={query}");
            Error {
                error: format!("{err}"),
            }
        }
    }
}
