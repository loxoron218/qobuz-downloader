//! Session management for authentication.

use {
    keyring::{
        StoredCredentials::{self, EmailPassword, Token},
        load, store,
    },
    qobuz_api::{api::service_state::QobuzApiService, errors::QobuzApiError},
};

use crate::{
    api_service::ApiServiceHandle,
    app_error::AppError::{self, NotAuthenticated},
    auth::keyring,
};

/// Events sent from background auth operations to the GUI thread.
#[derive(Clone, Debug)]
pub enum AuthEvent {
    /// Login succeeded.
    Authenticated {
        /// The authenticated user's ID.
        user_id: String,
    },
    /// Login failed with reason.
    AuthenticationFailed {
        /// Error description.
        error: String,
    },
}

/// Tracks the current authentication status.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum AuthState {
    /// No credentials stored or login required.
    #[default]
    Unauthenticated,
    /// Login in progress.
    Authenticating,
    /// Successfully authenticated with user ID.
    Authenticated {
        /// The authenticated user's ID.
        user_id: String,
    },
}

/// Performs login with email and password, storing credentials in the keyring.
///
/// This function is designed to be called from `gio::spawn_blocking`.
///
/// # Arguments
///
/// * `api_service` - Handle to the API service actor
/// * `email` - Qobuz account email
/// * `password` - Qobuz account password
///
/// # Returns
///
/// The authenticated user ID on success.
///
/// # Errors
///
/// Returns `AppError` if keyring storage or API login fails.
pub fn perform_login(
    api_service: &ApiServiceHandle,
    email: String,
    password: String,
) -> Result<String, AppError> {
    store(&EmailPassword {
        email: email.clone(),
        password: password.clone(),
    })?;
    let result: Result<String, QobuzApiError> = api_service.run(move |api| {
        api.login(&email, &password)?;
        Ok(extract_user_id(api))
    })?;
    let user_id = result?;
    println!("Login successful user_id={user_id}");
    Ok(user_id)
}

/// Performs login with user ID and auth token, storing credentials in the keyring.
///
/// This function is designed to be called from `gio::spawn_blocking`.
///
/// # Arguments
///
/// * `api_service` - Handle to the API service actor
/// * `user_id` - Qobuz user ID
/// * `auth_token` - User authentication token
///
/// # Returns
///
/// The authenticated user ID on success.
///
/// # Errors
///
/// Returns `AppError` if keyring storage or API login fails.
pub fn perform_token_login(
    api_service: &ApiServiceHandle,
    user_id: String,
    auth_token: String,
) -> Result<String, AppError> {
    store(&Token {
        user_id: user_id.clone(),
        auth_token: auth_token.clone(),
    })?;
    let result: Result<String, QobuzApiError> = api_service.run(move |api| {
        api.login_with_token(&user_id, &auth_token)?;
        Ok(user_id)
    })?;
    let user_id = result?;
    println!("Token login successful user_id={user_id}");
    Ok(user_id)
}

/// Attempts silent login using stored keyring credentials.
///
/// This function is designed to be called from `gio::spawn_blocking`.
///
/// # Arguments
///
/// * `api_service` - Handle to the API service actor
///
/// # Returns
///
/// The authenticated user ID on success.
///
/// # Errors
///
/// Returns `AppError` if no credentials are stored or login fails.
pub fn perform_keyring_login(api_service: &ApiServiceHandle) -> Result<String, AppError> {
    let creds = load()?.ok_or(NotAuthenticated)?;
    let user_id = authenticate_with_credentials(api_service, creds)?;
    println!("Keyring login successful user_id={user_id}");
    Ok(user_id)
}

/// Authenticates the API service using the stored credential type.
///
/// # Returns
///
/// The authenticated user ID on success.
///
/// # Errors
///
/// Returns `AppError` if API login with the stored credentials fails.
fn authenticate_with_credentials(
    api_service: &ApiServiceHandle,
    creds: StoredCredentials,
) -> Result<String, AppError> {
    match creds {
        EmailPassword { email, password } => api_service.run(move |api| {
            api.login(&email, &password)?;
            Ok(extract_user_id(api))
        })?,
        Token {
            user_id,
            auth_token,
        } => api_service.run(move |api| {
            api.login_with_token(&user_id, &auth_token)?;
            Ok(user_id)
        })?,
    }
}

/// Extracts a user ID from the API service.
///
/// Uses the auth token presence as a proxy since the API service does not expose `user_id`
/// directly.
fn extract_user_id(api: &QobuzApiService) -> String {
    if api.require_auth_token().is_ok() {
        "authenticated".to_string()
    } else {
        "unknown".to_string()
    }
}
