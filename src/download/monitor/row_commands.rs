//! Shared download row commands used by the queue factory and event loop.
//!
//! Model refresh plus cancel dispatch shared by
//! [`binding`](crate::download::monitor::binding) and
//! [`ledger`](crate::download::monitor::ledger) so those siblings never import
//! each other.

use {
    async_channel::Sender,
    libadwaita::{
        gio::ListStore,
        glib::BoxedAnyObject,
        prelude::{Cast, ListModelExt},
    },
};

use crate::download::progress::{DownloadCommand, DownloadRowData, DownloadTask};

/// Sends a download command without blocking the UI thread.
///
/// # Arguments
///
/// * `cmd_sender` - Sends download commands
/// * `cmd` - Command to dispatch
pub fn send_cancel_command(cmd_sender: &Sender<DownloadCommand>, cmd: DownloadCommand) {
    if let Err(e) = cmd_sender.try_send(cmd) {
        eprintln!("ERROR: Failed to send cancel command error={e}");
    }
}

/// Refreshes a specific item in the model by finding its position and splicing.
///
/// # Arguments
///
/// * `model` - List model backing the queue view
/// * `id` - Task identifier to refresh
/// * `task` - Fresh task snapshot to display
pub fn refresh_model_item(model: &ListStore, id: u64, task: &DownloadTask) {
    let n = model.n_items();
    for i in 0..n {
        let Some(data) = row_data_at(model, i) else {
            continue;
        };
        if data.task.id != id {
            continue;
        }
        let new_row = DownloadRowData {
            task: task.clone(),
            texture: data.texture,
        };
        model.splice(i, 1, &[BoxedAnyObject::new(new_row)]);
        break;
    }
}

/// Returns a clone of the row data at `index`, if the row is a download.
///
/// # Arguments
///
/// * `model` - List model backing the queue view
/// * `index` - Zero-based row position
#[must_use]
pub fn row_data_at(model: &ListStore, index: u32) -> Option<DownloadRowData> {
    let obj = model.item(index)?;
    let Ok(boxed) = obj.downcast::<BoxedAnyObject>() else {
        return None;
    };
    Some(boxed.borrow::<DownloadRowData>().clone())
}
