//! Download execution, cancellation, and result reporting.

use std::{
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering::Relaxed},
        mpsc::Receiver,
    },
    thread::{scope, spawn},
};

use {
    async_channel::Sender,
    qobuz_api::{
        api::service_state::QobuzApiService, errors::QobuzApiError::Canceled,
        metadata::config::MetadataConfig, sanitize::sanitize_filename,
    },
};

use crate::{
    api_service::ApiServiceHandle,
    app_error::AppError::{self, Api, Download},
    audio_quality::Quality,
    download::{
        destination::album_output_dir,
        progress::{
            DownloadCommand::{self, Finished},
            DownloadEvent::{self, Completed, Failed, Progress},
            DownloadItem::{self, Album, Artist, Playlist, Track},
            DownloadTask,
        },
    },
};

/// Pool of per-download cancellation flags, sized to the manager's
/// concurrency limit so every running download can claim one slot.
static CANCEL_SLOTS: [CancelSlot; MAX_CANCEL_SLOTS] =
    [CancelSlot::new(), CancelSlot::new(), CancelSlot::new()];

/// Maximum concurrent downloads (mirrors the manager's limit).
const MAX_CANCEL_SLOTS: usize = 3;

/// Flag for downloads that could not claim a slot; never set.
static UNUSED_FLAG: AtomicBool = AtomicBool::new(false);

/// One downloadable slot: a claim bit plus the flag handed to the API.
struct CancelSlot {
    /// Whether an executor currently owns this slot.
    claimed: AtomicBool,
    /// Cancellation flag checked by the cancellable API calls.
    flag: AtomicBool,
}

impl CancelSlot {
    /// Creates an unclaimed slot with a clear flag.
    const fn new() -> Self {
        Self {
            claimed: AtomicBool::new(false),
            flag: AtomicBool::new(false),
        }
    }
}

/// Claims the first free cancel slot, returning its index.
fn claim_cancel_slot() -> usize {
    for (index, slot) in CANCEL_SLOTS.iter().enumerate() {
        if !slot.claimed.swap(true, Relaxed) {
            return index;
        }
    }
    println!("WARN: no free cancel slot; download will not respond to cancel");
    usize::MAX
}

/// Releases a claimed slot, clearing its flag for the next download.
fn release_cancel_slot(index: usize) {
    if let Some(slot) = CANCEL_SLOTS.get(index) {
        slot.flag.store(false, Relaxed);
        slot.claimed.store(false, Relaxed);
    }
}

/// Returns the flag handed to the cancellable API for a claimed slot.
fn slot_flag(index: usize) -> &'static AtomicBool {
    CANCEL_SLOTS
        .get(index)
        .map_or(&UNUSED_FLAG, |slot| &slot.flag)
}

/// Spawns a detached executor thread for one download.
///
/// A scoped forwarder translates manager cancel messages into the
/// pooled `&'static AtomicBool` the cancellable API expects.
pub fn spawn_download(
    api_service: ApiServiceHandle,
    task: DownloadTask,
    evt_sender: Sender<DownloadEvent>,
    cmd_sender: Sender<DownloadCommand>,
    cancel_receiver: Receiver<()>,
) {
    drop(spawn(move || {
        run_download(
            &api_service,
            task,
            &evt_sender,
            &cmd_sender,
            cancel_receiver,
        );
    }));
}

/// Runs one download to completion, then releases its cancel slot.
fn run_download(
    api_service: &ApiServiceHandle,
    task: DownloadTask,
    evt_sender: &Sender<DownloadEvent>,
    cmd_sender: &Sender<DownloadCommand>,
    cancel_receiver: Receiver<()>,
) {
    let slot = claim_cancel_slot();
    let cancel = slot_flag(slot);
    let task_id = task.id;
    scope(|scope| {
        drop(scope.spawn(move || match cancel_receiver.recv() {
            Ok(()) => {
                println!("cancel requested for download {task_id}");
                cancel.store(true, Relaxed);
            }
            Err(error) => println!("cancel channel closed for download {task_id}: {error}"),
        }));
        let progress_evt_sender = evt_sender.clone();
        let progress_callback = move |items_completed: u32, total_items: u32| {
            send_event(
                &progress_evt_sender,
                Progress {
                    id: task_id,
                    items_completed,
                    total_items: Some(total_items),
                },
            );
        };

        let result = if cancel.load(Relaxed) {
            Err(Download {
                message: "Download cancelled".to_string(),
                cancelled: true,
            })
        } else {
            execute_download(
                api_service,
                task.item,
                task.quality,
                task.output_dir,
                cancel,
                progress_callback,
            )
        };

        match result {
            Ok(path) => {
                let display = path.display();
                println!("Download completed id={task_id} path={display}");
                send_event(evt_sender, Completed { id: task_id });
            }
            Err(err) if is_cancelled_error(&err) => {
                println!("Download aborted due to cancellation id={task_id} error={err}");
            }
            Err(err) => {
                eprintln!("ERROR: Download failed id={task_id} error={err}");
                report_download_error(&err, task_id, evt_sender);
            }
        }

        if let Err(err) = cmd_sender.send_blocking(Finished { id: task_id }) {
            eprintln!("ERROR: Failed to report download finish error={err}");
        }
    });
    release_cancel_slot(slot);
}

/// Sends a download event, logging any error if the receiver was dropped.
fn send_event(evt_sender: &Sender<DownloadEvent>, event: DownloadEvent) {
    if let Err(err) = evt_sender.send_blocking(event) {
        eprintln!("ERROR: Failed to send download event error={err}");
    }
}

/// Checks if an error is a cancellation error.
const fn is_cancelled_error(err: &AppError) -> bool {
    match err {
        Api(e) => matches!(e, Canceled),
        Download { cancelled, .. } => *cancelled,
        _ => false,
    }
}

/// Reports a failed download as a `Failed` event.
fn report_download_error(err: &AppError, task_id: u64, evt_sender: &Sender<DownloadEvent>) {
    send_event(
        evt_sender,
        Failed {
            id: task_id,
            error: err.to_string(),
        },
    );
}

/// Executes a single download through the API service actor.
///
/// # Errors
///
/// Returns `AppError` if the download or cancellation fails.
fn execute_download<F>(
    api_service: &ApiServiceHandle,
    item: DownloadItem,
    quality: Quality,
    output_dir: PathBuf,
    cancel: &'static AtomicBool,
    progress_callback: F,
) -> Result<PathBuf, AppError>
where
    F: Fn(u32, u32) + Send + Sync + 'static,
{
    let format_id: i32 = quality.into();

    api_service.run(move |api| {
        run_download_with_api(
            api,
            &item,
            quality,
            format_id,
            &output_dir,
            cancel,
            &progress_callback,
        )
    })?
}

/// Runs one download with direct API access on the actor thread.
///
/// # Errors
///
/// Returns `AppError` if API metadata fetch, track download, or cancellation fails.
fn run_download_with_api<F>(
    api: &mut QobuzApiService,
    item: &DownloadItem,
    quality: Quality,
    format_id: i32,
    output_dir: &Path,
    cancel: &AtomicBool,
    progress_callback: &F,
) -> Result<PathBuf, AppError>
where
    F: Fn(u32, u32),
{
    match item {
        Album {
            album_id,
            title,
            artist,
            ..
        } => {
            let album = api
                .get_album(album_id, Some("track_ids"))
                .map_err(AppError::from)?;
            let track_ids = album.track_ids.unwrap_or_default();
            let album_dir = album_output_dir(output_dir, artist, title, quality);
            download_album_tracks(
                api,
                &track_ids,
                format_id,
                &album_dir,
                cancel,
                progress_callback,
            )
        }
        Artist { artist_id, .. } => {
            let paths = api
                .download_artist_cancellable(
                    *artist_id,
                    format_id,
                    output_dir,
                    Some(&MetadataConfig::default()),
                    None,
                    Some(cancel),
                )
                .map_err(AppError::from)?;
            paths.into_iter().next().ok_or_else(|| Download {
                message: "No tracks downloaded for artist".to_string(),
                cancelled: false,
            })
        }
        Playlist { playlist_id, .. } => {
            let paths = api
                .download_playlist_cancellable(
                    playlist_id,
                    format_id,
                    output_dir,
                    Some(&MetadataConfig::default()),
                    Some(cancel),
                )
                .map_err(AppError::from)?;
            paths.into_iter().next().ok_or_else(|| Download {
                message: "No tracks downloaded".to_string(),
                cancelled: false,
            })
        }
        Track { track_id, .. } => {
            let track = api.get_track(*track_id).map_err(AppError::from)?;
            let album = track.album.as_ref();
            let from_album = album
                .and_then(|a| a.artist.as_ref())
                .and_then(|ar| ar.name.as_deref());
            let performer = track.performer.as_ref().and_then(|p| p.name.as_deref());
            let artist_name = from_album.or(performer).unwrap_or("Unknown Artist");
            let album_title = album
                .and_then(|a| a.title.as_deref())
                .unwrap_or("Unknown Album");
            let artist_dir = sanitize_filename(artist_name);
            let track_dir = output_dir
                .join(&artist_dir)
                .join(sanitize_filename(album_title));
            api.download_track_cancellable(
                *track_id,
                format_id,
                &track_dir,
                Some(&MetadataConfig::default()),
                Some(cancel),
            )
            .map_err(AppError::from)
        }
    }
}

/// Downloads all tracks from an album.
///
/// # Arguments
///
/// * `api` - API service reference
/// * `track_ids` - List of track IDs to download
/// * `format_id` - Audio format ID for download
/// * `output_dir` - Output directory for downloaded files
/// * `cancel` - Cancellation flag checked between tracks
/// * `progress_callback` - Called after each track download with (completed, total)
///
/// # Errors
///
/// Returns `AppError` if a track download is cancelled or no tracks were downloaded.
fn download_album_tracks<F>(
    api: &mut QobuzApiService,
    track_ids: &[i32],
    format_id: i32,
    output_dir: &Path,
    cancel: &AtomicBool,
    progress_callback: &F,
) -> Result<PathBuf, AppError>
where
    F: Fn(u32, u32),
{
    let total = u32::try_from(track_ids.len()).unwrap_or_default();
    let mut last_path: Option<PathBuf> = None;
    for (i, &tid) in track_ids.iter().enumerate() {
        if cancel.load(Relaxed) {
            return Err(Download {
                message: "Download cancelled".to_string(),
                cancelled: true,
            });
        }
        match api.download_track_cancellable(
            tid,
            format_id,
            output_dir,
            Some(&MetadataConfig::default()),
            Some(cancel),
        ) {
            Ok(path) => last_path = Some(path),
            Err(Canceled) => {
                return Err(Download {
                    message: "Download cancelled".to_string(),
                    cancelled: true,
                });
            }
            Err(e) => {
                eprintln!("ERROR: Failed to download album track track_id={tid} error={e}");
            }
        }
        let completed = u32::try_from(i).map_or(total, |n| n.saturating_add(1));
        progress_callback(completed, total);
    }
    last_path.ok_or_else(|| Download {
        message: "No tracks downloaded".to_string(),
        cancelled: false,
    })
}
