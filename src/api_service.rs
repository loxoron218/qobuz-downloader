//! Single-owner actor for the API service.
//!
//! Owns the `QobuzApiService` on a dedicated thread; callers submit
//! closures and receive results over a reply channel, so no locks or
//! shared ownership are needed to reach the service from any thread.

use std::{
    fmt::{Debug, Formatter, Result as FmtResult},
    sync::mpsc::{Receiver, Sender, channel},
    thread::spawn,
};

use qobuz_api::{
    api::service_state::QobuzApiService, errors::QobuzApiError::UnexpectedApiResponseError,
};

use crate::app_error::AppError;

/// Handle to the API service actor thread. Cloning is cheap.
#[derive(Clone)]
pub struct ApiServiceHandle {
    /// Channel sending jobs to the actor thread.
    sender: Sender<Job>,
}

impl ApiServiceHandle {
    /// Spawns the actor thread that owns `service`.
    #[must_use]
    pub fn new(service: QobuzApiService) -> Self {
        let (sender, receiver) = channel::<Job>();
        drop(spawn(move || {
            let mut service = service;
            serve(&receiver, &mut service);
        }));
        Self { sender }
    }

    /// Runs `job` with exclusive access to the API service.
    ///
    /// # Errors
    ///
    /// Returns an error if the actor thread has terminated.
    pub fn run<R>(
        &self,
        job: impl FnOnce(&mut QobuzApiService) -> R + Send + 'static,
    ) -> Result<R, AppError>
    where
        R: Send + 'static,
    {
        let (reply_sender, reply_receiver) = channel();
        self.sender
            .send(Job(Box::new(move |service| {
                drop(reply_sender.send(job(service)));
            })))
            .map_err(|error| {
                drop(error);
                unavailable()
            })?;
        reply_receiver.recv().map_err(|error| {
            AppError::from(UnexpectedApiResponseError {
                message: format!("API service unavailable: {error}"),
                status: None,
            })
        })
    }
}

impl Debug for ApiServiceHandle {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> FmtResult {
        formatter
            .debug_struct("ApiServiceHandle")
            .finish_non_exhaustive()
    }
}

/// A unit of work executed by the actor thread with exclusive service access.
struct Job(Box<dyn FnOnce(&mut QobuzApiService) + Send>);

/// Serves jobs on the actor thread until every handle is dropped.
fn serve(receiver: &Receiver<Job>, service: &mut QobuzApiService) {
    while let Ok(job) = receiver.recv() {
        (job.0)(service);
    }
}

/// Builds the error returned when the actor thread is gone.
fn unavailable() -> AppError {
    AppError::from(UnexpectedApiResponseError {
        message: "API service unavailable".into(),
        status: None,
    })
}
