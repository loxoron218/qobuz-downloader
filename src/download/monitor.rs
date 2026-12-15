//! Download monitor UI for active downloads and history.
//!
//! Uses a `PreferencesGroup` + `Clamp` layout with a `Stack` switching between
//! an empty `StatusPage` and a `ListView` with `SignalListItemFactory`.
//! Matches the original `qobuz-downloader` download page UX.

pub mod binding;
pub mod ledger;
pub mod row_commands;
pub mod traversal;

use {
    async_channel::Sender,
    libadwaita::{PreferencesGroup, gio::ListStore},
};

use crate::download::progress::DownloadCommand;

/// Widgets for the embedded download queue section (no `ToolbarView` wrapping).
#[derive(Clone, Debug)]
pub struct QueueSection {
    /// The preferences group containing the queue header and stack.
    pub group: PreferencesGroup,
}

/// Immutable context threaded through the download queue row lifecycle.
struct RowContext {
    /// Command sender for issuing download commands.
    cmd_sender: Sender<DownloadCommand>,
    /// List model backing the queue view.
    model: ListStore,
}

/// Returns an owned copy of a row context for use in a `move` closure.
fn clone_row_context(ctx: &RowContext) -> RowContext {
    RowContext {
        cmd_sender: ctx.cmd_sender.clone(),
        model: ctx.model.clone(),
    }
}
