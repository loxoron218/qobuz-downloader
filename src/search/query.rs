//! Search query logic for catalog search with scope support.

use std::{
    fmt::{Debug, Formatter, Result as FmtResult},
    sync::atomic::{AtomicU64, Ordering::Relaxed},
};

use {
    async_channel::Sender, libadwaita::gio::spawn_blocking,
    qobuz_api::api::content::records::SearchResult,
};

use crate::{
    api_service::ApiServiceHandle,
    app_error::AppError,
    search::query::{
        SearchEvent::{Error, Results},
        SearchScope::{Albums, All, Artists, Playlists, Tracks},
    },
};

/// Monotonic source of search query IDs; the newest query wins and
/// stale responses are dropped in `execute_search_scoped`.
static NEXT_QUERY_ID: AtomicU64 = AtomicU64::new(0);

/// Manages search queries and dispatches results to the GUI thread.
#[derive(Clone)]
pub struct SearchController {
    /// Handle to the API service actor.
    api_service: ApiServiceHandle,
}

impl SearchController {
    /// Creates a new search controller.
    #[must_use]
    pub const fn new(api_service: ApiServiceHandle) -> Self {
        Self { api_service }
    }

    /// Submits a scoped search query.
    pub fn search_scoped(&self, query: &str, scope: SearchScope, sender: Sender<SearchEvent>) {
        if query.trim().is_empty() {
            return;
        }

        let query_id = NEXT_QUERY_ID.fetch_add(1, Relaxed);
        let api_service = self.api_service.clone();
        let query = query.to_string();

        drop(spawn_blocking(move || {
            execute_search_scoped(query, scope, query_id, &api_service, &sender);
        }));
    }
}

impl Debug for SearchController {
    fn fmt(&self, f: &mut Formatter<'_>) -> FmtResult {
        f.debug_struct("SearchController").finish_non_exhaustive()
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
        result: Box<SearchResult>,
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
    api_service: &ApiServiceHandle,
    sender: &Sender<SearchEvent>,
) {
    let query_for_search = query.clone();
    let result = api_service
        .run(move |api| {
            let result = match scope {
                All => api.search_catalog(&query_for_search, Some(20), None),
                Albums => api
                    .search_albums(&query_for_search, Some(20), None)
                    .map(|a| SearchResult {
                        albums: Some(a),
                        artists: None,
                        tracks: None,
                        playlists: None,
                    }),
                Tracks => api
                    .search_tracks(&query_for_search, Some(20), None)
                    .map(|t| SearchResult {
                        albums: None,
                        artists: None,
                        tracks: Some(t),
                        playlists: None,
                    }),
                Artists => api
                    .search_artists(&query_for_search, Some(20), None)
                    .map(|a| SearchResult {
                        albums: None,
                        artists: Some(a),
                        tracks: None,
                        playlists: None,
                    }),
                Playlists => api
                    .search_playlists(&query_for_search, Some(20), None)
                    .map(|p| SearchResult {
                        albums: None,
                        artists: None,
                        tracks: None,
                        playlists: Some(p),
                    }),
            };
            result.map_err(AppError::from)
        })
        .unwrap_or_else(Err);

    if is_stale_query(query_id, &query) {
        return;
    }

    let event = search_result_to_event(result, query);

    if let Err(err) = sender.send_blocking(event) {
        eprintln!("ERROR: Failed to send search event error={err}");
    }
}

/// Checks if the current search query is stale.
fn is_stale_query(query_id: u64, query: &str) -> bool {
    let stale = NEXT_QUERY_ID.load(Relaxed) != query_id.saturating_add(1);
    if stale {
        println!("Discarding stale search result query={query}");
    }
    stale
}

/// Converts a search result into a `SearchEvent`.
fn search_result_to_event(result: Result<SearchResult, AppError>, query: String) -> SearchEvent {
    match result {
        Ok(result) => {
            println!("Search completed query={query}");
            Results {
                query,
                result: Box::new(result),
            }
        }
        Err(err) => {
            eprintln!("ERROR: Search failed error={err} query={query}");
            Error {
                error: format!("{err}"),
            }
        }
    }
}
