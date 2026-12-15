//! Application state management.

use std::{
    fmt::{Debug, Formatter, Result},
    sync::{Mutex, OnceLock},
};

use qobuz_api::api::service_state::QobuzApiService;

use crate::{
    api_service::ApiServiceHandle,
    auth::session::AuthState,
    cover_art::cache::CoverArtCache,
    preferences::settings::{AppSettings, load_settings},
};

/// Process-wide authentication-state lock; the application has a
/// single window, so one shared lock backs every `AppState`.
static AUTH_STATE: OnceLock<Mutex<AuthState>> = OnceLock::new();

/// Process-wide settings lock, shared like [`AUTH_STATE`]. It is only
/// ever taken on short paths (brief reads/writes), never held across
/// calls into the API service.
static SETTINGS: OnceLock<Mutex<AppSettings>> = OnceLock::new();

/// Central application state shared across modules.
pub struct AppState {
    /// Handle to the API service actor thread.
    pub api_service: ApiServiceHandle,
    /// User preferences.
    pub settings: &'static Mutex<AppSettings>,
    /// Current authentication status.
    pub auth_state: &'static Mutex<AuthState>,
    /// In-memory cover art texture cache.
    pub cover_art_cache: CoverArtCache,
}

impl AppState {
    /// Creates a new `AppState` with the given API service and loaded settings.
    #[must_use]
    pub fn new(api_service: QobuzApiService) -> Self {
        let settings = load_settings();
        println!(
            "AppState initialized download_directory={} default_quality={}",
            settings.download_directory.display(),
            settings.default_quality
        );
        Self {
            api_service: ApiServiceHandle::new(api_service),
            settings: SETTINGS.get_or_init(|| Mutex::new(settings)),
            auth_state: AUTH_STATE.get_or_init(|| Mutex::new(AuthState::default())),
            cover_art_cache: CoverArtCache::new(),
        }
    }
}

impl Debug for AppState {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> Result {
        formatter.debug_struct("AppState").finish_non_exhaustive()
    }
}
