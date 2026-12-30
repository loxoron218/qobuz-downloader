//! Download queue section builder and event loop.
//!
//! Builds the `PreferencesGroup` queue UI and drives it from download events.

use std::{collections::HashMap, hint::black_box, time::SystemTime};

use {
    async_channel::{Receiver, Sender},
    libadwaita::{
        PreferencesGroup, StatusPage,
        gio::ListStore,
        glib::{BoxedAnyObject, MainContext},
        gtk::{
            Align::Start,
            Box, Button, Label, ListView, NoSelection,
            Orientation::{Horizontal, Vertical},
            PolicyType::Automatic,
            ScrolledWindow, Stack,
            accessible::Property::Label as PropertyLabel,
        },
        prelude::{
            AccessibleExtManual, BoxExt, ButtonExt, ListModelExt, PreferencesGroupExt, WidgetExt,
        },
    },
};

use crate::download::{
    monitor::{
        QueueSection,
        binding::setup_download_queue_factory,
        row_commands::{refresh_model_item, row_data_at, send_cancel_command},
    },
    progress::{
        DownloadCommand::{self, Cancel},
        DownloadEvent::{self, Cancelled, Completed, Failed, Progress, Started},
        DownloadRowData,
        DownloadStatus::{
            Active, Cancelled as StatusCancelled, Completed as StatusCompleted,
            Failed as ItemFailed, Queued,
        },
        DownloadTask,
    },
};

/// Queue header widgets for the download section.
struct QueueHeader {
    /// Group holding the queue header and stack.
    group: PreferencesGroup,
    /// Cancel-all action button.
    cancel_button: Button,
}

/// Builds the download queue section (`PreferencesGroup` with header, empty/active
/// states) and starts the event loop. Returns the section components for embedding
/// into a dashboard or other container.
///
/// # Arguments
///
/// * `evt_receiver` - Receives download progress events
/// * `cmd_sender` - Sends download commands
#[must_use]
pub fn build_queue_section(
    evt_receiver: Receiver<DownloadEvent>,
    cmd_sender: Sender<DownloadCommand>,
) -> QueueSection {
    let queue_header = build_queue_header();
    let download_queue_group = queue_header.group;
    let cancel_all_button = queue_header.cancel_button;

    let stack = Stack::builder()
        .css_classes(["queue-stack"])
        .tooltip_text("Download queue views")
        .build();

    let empty_page = StatusPage::builder()
        .icon_name("folder-download-symbolic")
        .title("No Active Downloads")
        .description("Your download queue is empty. Search for music to start downloading.")
        .vexpand(true)
        .css_classes(["empty-queue-page"])
        .tooltip_text("Empty download queue")
        .build();

    let empty_stack_page = stack.add_named(&empty_page, Some("empty"));
    for _ in [black_box(empty_stack_page)] {}

    let model = ListStore::new::<BoxedAnyObject>();
    let no_selection = NoSelection::new(Some(model.clone()));
    let queue_list = ListView::builder()
        .model(&no_selection)
        .factory(&setup_download_queue_factory(&cmd_sender, &model))
        .css_classes(["view", "queue-list"])
        .tooltip_text("Download queue list")
        .build();

    let scrolled = ScrolledWindow::builder()
        .vexpand(true)
        .hscrollbar_policy(Automatic)
        .vscrollbar_policy(Automatic)
        .child(&queue_list)
        .css_classes(["frame", "queue-scrolled-window"])
        .tooltip_text("Scrollable download queue")
        .build();

    let content_stack_page = stack.add_named(&scrolled, Some("content"));
    for _ in [black_box(content_stack_page)] {}
    stack.set_visible_child_name("empty");

    download_queue_group.add(&stack);

    {
        let btn = cancel_all_button.clone();
        let visible_handler = stack.connect_visible_child_name_notify(move |s| {
            btn.set_sensitive(s.visible_child_name() != Some("empty".into()));
        });
        for _ in [black_box(visible_handler)] {}
    }

    {
        let model = model;
        let stack = stack;

        setup_cancel_all(&cancel_all_button, cmd_sender, model.clone(), stack.clone());

        spawn_download_event_loop(evt_receiver, model, stack);
    }

    download_queue_group.update_property(&[PropertyLabel("Download queue section")]);
    QueueSection {
        group: download_queue_group,
    }
}

/// Processes download events on the main loop and updates the queue model.
fn spawn_download_event_loop(
    evt_receiver: Receiver<DownloadEvent>,
    model: ListStore,
    stack: Stack,
) {
    drop(MainContext::default().spawn_local(async move {
        let mut tasks: HashMap<u64, DownloadTask> = HashMap::new();
        while let Ok(event) = evt_receiver.recv().await {
            handle_event(&event, &model, &stack, &mut tasks);
        }
    }));
}

/// Collects IDs of queued or active tasks currently shown in the model.
fn active_task_ids(model: &ListStore) -> Vec<u64> {
    let mut ids = Vec::new();
    let n = model.n_items();
    for i in 0..n {
        let Some(data) = row_data_at(model, i) else {
            continue;
        };
        if matches!(data.task.status, Queued | Active) {
            ids.push(data.task.id);
        }
    }
    ids
}

/// Sets up the "Cancel All" button signal handler.
fn setup_cancel_all(
    button: &Button,
    cmd_sender: Sender<DownloadCommand>,
    model: ListStore,
    stack: Stack,
) {
    let cancel_all_handler = button.connect_clicked(move |_| {
        let ids = active_task_ids(&model);

        for &id in &ids {
            send_cancel_command(&cmd_sender, Cancel { id });
        }

        model.remove_all();
        stack.set_visible_child_name("empty");
    });
    for _ in [black_box(cancel_all_handler)] {}
}

/// Handles a download event, updating the mirror map and the model.
fn handle_event(
    event: &DownloadEvent,
    model: &ListStore,
    stack: &Stack,
    tasks: &mut HashMap<u64, DownloadTask>,
) {
    match event {
        Started { id, task } => {
            drop(tasks.insert(*id, task.as_ref().clone()));
            let row = DownloadRowData {
                task: task.as_ref().clone(),
                texture: None,
            };
            model.append(&BoxedAnyObject::new(row));
            if model.n_items() > 0 {
                stack.set_visible_child_name("content");
            }
        }
        Progress {
            id,
            items_completed,
            total_items,
        } => {
            if let Some(task) = tasks.get_mut(id) {
                task.progress.items_completed = *items_completed;
                task.progress.total_items = *total_items;
            }
            refresh_from_mirror(model, tasks, *id);
        }
        Completed { id, .. } => {
            if let Some(task) = tasks.get_mut(id) {
                task.status = StatusCompleted;
                task.completed_at = Some(SystemTime::now());
            }
            refresh_from_mirror(model, tasks, *id);
        }
        Cancelled { id } => {
            if let Some(task) = tasks.get_mut(id) {
                task.status = StatusCancelled;
                task.completed_at = Some(SystemTime::now());
            }
            refresh_from_mirror(model, tasks, *id);
        }
        Failed { id, error } => {
            eprintln!("ERROR: Download failed task_id={id} error={error}");
            if let Some(task) = tasks.get_mut(id).filter(|t| t.status != StatusCancelled) {
                task.status = ItemFailed;
            }
            if let Some(task) = tasks.get_mut(id) {
                task.completed_at = Some(SystemTime::now());
            }
            refresh_from_mirror(model, tasks, *id);
        }
    }
}

/// Refreshes one model row from the mirror map when the task is known.
fn refresh_from_mirror(model: &ListStore, tasks: &HashMap<u64, DownloadTask>, id: u64) {
    if let Some(task) = tasks.get(&id) {
        refresh_model_item(model, id, task);
    }
}

/// Builds the download queue header with title and cancel-all button.
///
/// # Returns
///
/// Queue header widgets.
fn build_queue_header() -> QueueHeader {
    let download_queue_group = PreferencesGroup::builder()
        .css_classes(["download-queue-group"])
        .tooltip_text("Download queue")
        .build();
    download_queue_group.update_property(&[PropertyLabel("Download queue")]);

    let queue_header_box = Box::builder()
        .orientation(Horizontal)
        .spacing(12)
        .css_classes(["queue-header"])
        .tooltip_text("Queue header")
        .build();

    let queue_title_label = Label::builder()
        .label("Download Queue")
        .css_classes(["heading"])
        .tooltip_text("Download queue title")
        .halign(Start)
        .build();

    let queue_subtitle_label = Label::builder()
        .label("Active downloads and queued items")
        .css_classes(["dim-label"])
        .tooltip_text("Queue description")
        .halign(Start)
        .build();

    let header_content = Box::builder()
        .orientation(Vertical)
        .spacing(6)
        .hexpand(true)
        .halign(Start)
        .css_classes(["queue-header-content"])
        .tooltip_text("Queue summary")
        .build();
    header_content.append(&queue_title_label);
    header_content.append(&queue_subtitle_label);

    let cancel_all_button = Button::builder()
        .icon_name("process-stop-symbolic")
        .tooltip_text("Cancel all downloads")
        .css_classes(["flat", "image-button"])
        .sensitive(false)
        .build();

    queue_header_box.append(&header_content);
    queue_header_box.append(&cancel_all_button);

    download_queue_group.add(&queue_header_box);
    QueueHeader {
        group: download_queue_group,
        cancel_button: cancel_all_button,
    }
}
