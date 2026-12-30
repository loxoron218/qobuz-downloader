//! Single-owner download manager thread.
//!
//! Owns the task map, the pending queue, and the per-download cancel
//! senders. Executor threads report completion back over the command
//! channel, which frees a concurrency slot for the next pending task.

use std::{
    collections::{HashMap, VecDeque},
    sync::mpsc::{Sender, channel},
    thread::spawn,
    time::SystemTime,
};

use async_channel::{Receiver, Sender as AsyncSender};

use crate::{
    api_service::ApiServiceHandle,
    download::{
        manager::execution::spawn_download,
        progress::{
            DownloadCommand::{self, Cancel, Enqueue, Finished, Shutdown},
            DownloadEvent::{self, Cancelled, Started},
            DownloadStatus::{Active, Cancelled as StatusCancelled},
            DownloadTask,
        },
    },
};

/// Maximum number of downloads running at once.
const MAX_ACTIVE: usize = 3;

/// Spawns the manager thread that owns all download state.
pub fn run_download_worker(
    api_service: &ApiServiceHandle,
    cmd_sender: AsyncSender<DownloadCommand>,
    cmd_receiver: Receiver<DownloadCommand>,
    evt_sender: AsyncSender<DownloadEvent>,
) {
    let api_service = api_service.clone();
    drop(spawn(move || {
        manager_loop(&api_service, &cmd_sender, &cmd_receiver, &evt_sender);
    }));
}

/// Runs the manager loop until `Shutdown` or all senders are dropped.
fn manager_loop(
    api_service: &ApiServiceHandle,
    cmd_sender: &AsyncSender<DownloadCommand>,
    cmd_receiver: &Receiver<DownloadCommand>,
    evt_sender: &AsyncSender<DownloadEvent>,
) {
    let mut tasks: HashMap<u64, DownloadTask> = HashMap::new();
    let mut pending: VecDeque<DownloadTask> = VecDeque::new();
    let mut active: HashMap<u64, Sender<()>> = HashMap::new();

    while let Ok(cmd) = cmd_receiver.recv_blocking() {
        match cmd {
            Enqueue { task } => {
                let task = *task;
                let id = task.id;
                drop(tasks.insert(id, task.clone()));
                pending.push_back(task);
                promote(
                    api_service,
                    evt_sender,
                    cmd_sender,
                    &mut tasks,
                    &mut pending,
                    &mut active,
                );
            }
            Cancel { id } => {
                handle_cancel(id, evt_sender, &mut tasks, &mut pending, &active);
            }
            Finished { id } => {
                drop(active.remove(&id));
                promote(
                    api_service,
                    evt_sender,
                    cmd_sender,
                    &mut tasks,
                    &mut pending,
                    &mut active,
                );
            }
            Shutdown => {
                println!("Download manager shutting down active={}", active.len());
                return;
            }
        }
    }
}

/// Starts pending downloads while concurrency slots are free.
fn promote(
    api_service: &ApiServiceHandle,
    evt_sender: &AsyncSender<DownloadEvent>,
    cmd_sender: &AsyncSender<DownloadCommand>,
    tasks: &mut HashMap<u64, DownloadTask>,
    pending: &mut VecDeque<DownloadTask>,
    active: &mut HashMap<u64, Sender<()>>,
) {
    while active.len() < MAX_ACTIVE {
        let Some(task) = pending.pop_front() else {
            break;
        };
        if task.status == StatusCancelled {
            continue;
        }
        let id = task.id;
        if let Some(stored) = tasks.get_mut(&id) {
            stored.status = Active;
        }
        send_event(
            evt_sender,
            Started {
                id,
                task: Box::new(task.clone()),
            },
        );
        let (cancel_sender, cancel_receiver) = channel::<()>();
        drop(active.insert(id, cancel_sender));
        spawn_download(
            api_service.clone(),
            task,
            evt_sender.clone(),
            cmd_sender.clone(),
            cancel_receiver,
        );
    }
}

/// Signals cancellation to the executor and marks the task cancelled.
fn handle_cancel(
    id: u64,
    evt_sender: &AsyncSender<DownloadEvent>,
    tasks: &mut HashMap<u64, DownloadTask>,
    pending: &mut VecDeque<DownloadTask>,
    active: &HashMap<u64, Sender<()>>,
) {
    println!("Download cancelled id={id}");

    if let Some(sender) = active.get(&id)
        && sender.send(()).is_err()
    {
        eprintln!("WARN: cancel signal for download {id} had no receiver");
    }
    pending.retain(|task| task.id != id);

    if let Some(task) = tasks.get_mut(&id) {
        task.status = StatusCancelled;
        task.completed_at = Some(SystemTime::now());
        send_event(evt_sender, Cancelled { id });
    }
}

/// Sends a download event, logging any error if the receiver was dropped.
fn send_event(evt_sender: &AsyncSender<DownloadEvent>, event: DownloadEvent) {
    if let Err(err) = evt_sender.send_blocking(event) {
        eprintln!("ERROR: Failed to send download event error={err}");
    }
}
