//! Download manager with concurrency control.

pub mod execution;
pub mod pool;

use std::fmt::{Debug, Formatter, Result};

use async_channel::{Receiver, Sender, bounded, unbounded};

use crate::{
    api_service::ApiServiceHandle,
    download::{
        manager::pool::run_download_worker,
        progress::{DownloadCommand, DownloadEvent},
    },
};

/// Manages download queue, concurrency slots, and task tracking.
///
/// Task state lives exclusively on the manager thread; the UI keeps a
/// mirror updated from `DownloadEvent`s.
pub struct DownloadManager {
    /// Command channel sender.
    cmd_sender: Sender<DownloadCommand>,
    /// Command channel receiver.
    cmd_receiver: Receiver<DownloadCommand>,
    /// Event channel sender.
    evt_sender: Sender<DownloadEvent>,
    /// Event channel receiver.
    evt_receiver: Receiver<DownloadEvent>,
}

impl DownloadManager {
    /// Creates a new download manager.
    #[must_use]
    pub fn new() -> Self {
        let (cmd_sender, cmd_receiver) = bounded::<DownloadCommand>(16);
        let (evt_sender, evt_receiver) = unbounded::<DownloadEvent>();

        Self {
            cmd_sender,
            cmd_receiver,
            evt_sender,
            evt_receiver,
        }
    }

    /// Returns the command sender for enqueuing/cancelling downloads.
    #[must_use]
    pub fn cmd_sender(&self) -> Sender<DownloadCommand> {
        self.cmd_sender.clone()
    }

    /// Returns the event receiver for receiving download progress updates.
    #[must_use]
    pub fn evt_receiver(&self) -> Receiver<DownloadEvent> {
        self.evt_receiver.clone()
    }

    /// Starts the download manager thread.
    pub fn start_worker(&self, api_service: &ApiServiceHandle) {
        run_download_worker(
            api_service,
            self.cmd_sender.clone(),
            self.cmd_receiver.clone(),
            self.evt_sender.clone(),
        );
    }
}

impl Debug for DownloadManager {
    fn fmt(&self, f: &mut Formatter<'_>) -> Result {
        f.debug_struct("DownloadManager").finish_non_exhaustive()
    }
}

impl Default for DownloadManager {
    fn default() -> Self {
        Self::new()
    }
}
