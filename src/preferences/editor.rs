//! Preferences editor UI.

use std::{
    hint::black_box,
    path::PathBuf,
    sync::{Mutex, OnceLock, PoisonError},
};

use libadwaita::{
    ActionRow, ComboRow, PreferencesDialog, PreferencesGroup, PreferencesPage,
    gio::{Cancellable, File},
    glib::{Error, WeakRef},
    gtk::{Align::Center, Button, FileDialog, StringList, Window, accessible::Property::Label},
    prelude::{
        AccessibleExtManual, ActionRowExt, AdwDialogExt, ButtonExt, ComboRowExt, FileExt, IsA,
        ObjectExt, PreferencesDialogExt, PreferencesGroupExt, PreferencesPageExt,
    },
};

use crate::{
    audio_quality::Quality::{self, Flac16_44, Flac24_96, Flac24_192, Mp3_320},
    auth::{
        keyring::delete,
        session::AuthState::{self, Unauthenticated},
    },
    preferences::settings::{AppSettings, save_settings},
};

/// Directory chosen in the open preferences dialog; one dialog at a time.
static SELECTED_DIR: OnceLock<Mutex<PathBuf>> = OnceLock::new();

/// Reads the stored default audio quality from the shared settings.
///
/// # Arguments
///
/// * `settings` - Shared application settings
///
/// # Returns
///
/// * `Quality` - The stored default audio quality
pub fn initial_quality(settings: &'static Mutex<AppSettings>) -> Quality {
    settings
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .default_quality
}

/// Maps a `Quality` value to the `ComboRow` selected index.
const fn quality_to_index(quality: Quality) -> u32 {
    match quality {
        Mp3_320 => 0,
        Flac16_44 => 1,
        Flac24_96 => 2,
        Flac24_192 => 3,
    }
}

/// Maps a `ComboRow` selected index to a `Quality` value.
const fn index_to_quality(index: u32) -> Quality {
    match index {
        0 => Mp3_320,
        2 => Flac24_96,
        3 => Flac24_192,
        _ => Flac16_44,
    }
}

/// Handles the result of a folder selection dialog.
fn on_folder_selected(
    selected_dir: &'static Mutex<PathBuf>,
    dir_row: &ActionRow,
    result: Result<File, Error>,
) {
    let Ok(file) = result else { return };
    let Some(path) = file.path() else { return };
    selected_dir
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone_from(&path);
    dir_row.set_subtitle(&path.display().to_string());
}

/// Connects the browse button to open a folder selection dialog.
fn connect_folder_picker(
    window: &impl IsA<Window>,
    selected_dir: &'static Mutex<PathBuf>,
    directory_row: &ActionRow,
    browse_button: &Button,
) {
    let window = window.clone();
    let dir_row = directory_row.clone();
    let browse_clicked = browse_button.connect_clicked(move |_| {
        let file_dialog = FileDialog::new();
        file_dialog.set_title("Select Download Directory");

        let dir_path = selected_dir
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .to_path_buf();
        if let Some(parent) = dir_path.parent() {
            file_dialog.set_initial_folder(Some(&File::for_path(parent)));
        }

        let dir_row = dir_row.clone();
        file_dialog.select_folder(Some(&window), Option::<&Cancellable>::None, move |result| {
            on_folder_selected(selected_dir, &dir_row, result);
        });
    });
    for _ in [black_box(browse_clicked)] {}
}

/// Returns the selected download directory as a display string for the directory row subtitle.
///
/// # Arguments
///
/// * `selected_dir` - Shared selected directory path
///
/// # Returns
///
/// * `String` - Display form of the selected directory
fn directory_subtitle(selected_dir: &'static Mutex<PathBuf>) -> String {
    selected_dir
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .display()
        .to_string()
}

/// Builds and returns a `PreferencesDialog`.
///
/// # Arguments
///
/// * `settings` - Shared application settings
/// * `auth_state` - Shared authentication state
/// * `on_logout` - Callback invoked when the user clicks the Logout button
/// * `window` - Parent window for presenting the file chooser dialog
pub fn build(
    settings: &'static Mutex<AppSettings>,
    auth_state: &'static Mutex<AuthState>,
    on_logout: Box<dyn Fn() + 'static>,
    window: &impl IsA<Window>,
) -> PreferencesDialog {
    let dialog = PreferencesDialog::new();

    let download_page = PreferencesPage::builder()
        .title("Download Settings")
        .icon_name("folder-download-symbolic")
        .css_classes(["download-page"])
        .tooltip_text("Download settings page")
        .build();
    download_page.update_property(&[Label("Download settings page")]);

    let download_group = PreferencesGroup::builder()
        .title("Download")
        .css_classes(["download-group"])
        .tooltip_text("Download settings")
        .build();

    let dir_path = {
        let guard = settings.lock().unwrap_or_else(PoisonError::into_inner);
        guard.download_directory.clone()
    };

    let selected_dir: &'static Mutex<PathBuf> = SELECTED_DIR.get_or_init(|| Mutex::new(dir_path));

    let directory_row = ActionRow::builder()
        .title("Download Directory")
        .subtitle(directory_subtitle(selected_dir))
        .css_classes(["directory-row"])
        .tooltip_text("Download directory setting")
        .build();

    let browse_button = Button::builder()
        .label("Browse")
        .css_classes(["flat", "text-button"])
        .tooltip_text("Choose download directory")
        .build();
    directory_row.add_suffix(&browse_button);

    connect_folder_picker(window, selected_dir, &directory_row, &browse_button);

    let quality_model = StringList::new(&[
        "MP3 320kbps",
        "FLAC 16-bit / 44.1kHz",
        "FLAC 24-bit / 96kHz",
        "FLAC 24-bit / 192kHz",
    ]);

    let default_quality = initial_quality(settings);

    let quality_row = ComboRow::builder()
        .title("Default Audio Quality")
        .subtitle("Quality for downloads from search results")
        .model(&quality_model)
        .selected(quality_to_index(default_quality))
        .css_classes(["quality-row"])
        .tooltip_text("Default audio quality")
        .build();

    download_group.add(&directory_row);
    download_group.add(&quality_row);

    let credential_group = PreferencesGroup::builder()
        .title("Account")
        .css_classes(["account-group"])
        .tooltip_text("Account settings")
        .build();

    let logout_button = Button::builder()
        .label("Logout")
        .css_classes(["destructive-action", "flat", "text-button"])
        .tooltip_text("Log out of Qobuz")
        .halign(Center)
        .build();

    let logout_row = ActionRow::builder()
        .title("Sign Out")
        .css_classes(["logout-row"])
        .tooltip_text("Sign out of your account")
        .build();
    logout_row.add_suffix(&logout_button);

    credential_group.add(&logout_row);

    download_page.add(&download_group);
    download_page.add(&credential_group);

    dialog.add(&download_page);

    {
        let quality_row = quality_row;

        let dialog_closed = dialog.connect_closed(move |_| {
            save_preferences_from_dialog(settings, selected_dir, &quality_row);
        });
        for _ in [black_box(dialog_closed)] {}
    }

    {
        let dialog_weak = dialog.downgrade();
        let logout_clicked = logout_button.connect_clicked(move |_| {
            perform_logout(auth_state, &dialog_weak, &on_logout);
        });
        for _ in [black_box(logout_clicked)] {}
    }

    dialog
}

/// Saves preferences from the dialog widgets to settings.
fn save_preferences_from_dialog(
    settings: &'static Mutex<AppSettings>,
    selected_dir: &'static Mutex<PathBuf>,
    quality_row: &ComboRow,
) {
    let mut settings = settings.lock().unwrap_or_else(PoisonError::into_inner);
    let dir = selected_dir.lock().unwrap_or_else(PoisonError::into_inner);
    if !dir.as_os_str().is_empty() {
        settings.download_directory.clone_from(&dir);
    }
    drop(dir);
    let new_quality = index_to_quality(quality_row.selected());
    settings.default_quality = new_quality;
    println!(
        "Preferences saved download_directory={} default_quality={new_quality}",
        settings.download_directory.display()
    );
    if let Err(err) = save_settings(&settings) {
        eprintln!("ERROR: Failed to save preferences error={err}");
    }
    drop(settings);
}

/// Performs logout: deletes keyring, resets auth, closes dialog, invokes callback.
fn perform_logout(
    auth_state: &'static Mutex<AuthState>,
    dialog_weak: &WeakRef<PreferencesDialog>,
    on_logout: &dyn Fn(),
) {
    if let Err(err) = delete() {
        eprintln!("ERROR: Failed to delete keyring credentials error={err}");
    }
    {
        let mut guard = auth_state.lock().unwrap_or_else(PoisonError::into_inner);
        *guard = Unauthenticated;
    }
    if let Some(dialog) = dialog_weak.upgrade() {
        let closed = dialog.close();
        for _ in [black_box(closed)] {}
    }
    on_logout();
}
