//! The autostart entry under the app's earlier name. Settings are `config/legacy_names.rs`, alert
//! lines `ai/hooks/legacy_names.rs`, the installer `nsis/legacy.nsh`. Also what the person is told
//! once about the earlier app, and the GNOME extension it installed.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};

use auto_launch::{AutoLaunch, AutoLaunchBuilder, MacOSLaunchMode};
use serde::Serialize;
use tauri::{AppHandle, Manager, Runtime, State};
use tauri_plugin_autostart::ManagerExt;

use crate::config::{self, Adoption};

const OLD_NAME: &str = "Kivori";
/// Written into the data folder once the person has read that the old app is still there.
const OLD_APP_TOLD: &str = "old-app-told.txt";
/// Written into the data folder when the person switches "start with the computer" on or off here.
const STARTUP_CHOSEN: &str = "startup-chosen.txt";
/// Left for the start after a restart that the person asked for, so that it shows the window.
const SHOW_ONCE: &str = "show-window-once.txt";

const OLD_EXTENSION: &str = "kivori-focus@cunilab.id";

/// Takes away the GNOME extension the earlier app installed for itself, turning it off with
/// `disable` first. `trusted.json` is a file only the app writes, and it names the app's program:
/// a folder without it, or whose program is still there, is left alone. So is one whose program ran
/// from an AppImage: its temporary mount is gone whenever the app is closed.
pub fn remove_old_extension(data_home: &Path, disable: impl FnOnce(&str)) -> bool {
    let folder = data_home.join("gnome-shell/extensions").join(OLD_EXTENSION);
    let program = fs::read(folder.join("trusted.json"))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
        .and_then(|trusted| trusted["executable"].as_str().map(PathBuf::from));
    let mounted = |program: &Path| {
        program
            .components()
            .any(|part| part.as_os_str().to_string_lossy().starts_with(".mount_"))
    };
    if program.is_none_or(|program| mounted(&program) || program.exists()) {
        return false;
    }
    disable(OLD_EXTENSION);
    fs::remove_dir_all(folder).is_ok()
}

/// What there is to tell in this run. Each thing is told once; closing or answering it ends it.
pub struct CarryOver {
    /// This start carried out the person's answer about the settings, or could not.
    answer_tried: bool,
    data: Option<PathBuf>,
    /// What is still open about the settings.
    settings: Mutex<Option<Adoption>>,
    /// Settings files that were not there when this run started; it runs without them.
    missing_settings: Vec<PathBuf>,
    /// Where to note that the old app was mentioned; `None` when there is nothing to mention.
    mention: Option<PathBuf>,
    mentioned: AtomicBool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum SettingsState {
    /// Some did not come over; the next start tries again.
    Pending,
    /// The same, and that could not be noted either.
    Unmarked,
    /// Both versions exist and differ: which to use?
    Ask,
    /// The earlier ones were chosen and are not in place yet.
    Switching,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CarryOverDto {
    pub old_name: &'static str,
    pub settings: Option<SettingsState>,
    /// Where this app's settings are kept before earlier ones take their place.
    pub kept_folder: String,
    /// Files that should be in `kept_folder` and are not. While one is missing, this app's settings
    /// cannot be put back.
    pub missing_copies: Vec<String>,
    /// Full paths of this app's own settings that were gone when it started.
    pub missing_settings: Vec<String>,
    /// macOS: the old app is still in an Applications folder, and nothing removes it.
    pub old_app_installed: bool,
}

impl CarryOver {
    /// `applications` are the folders a dragged-in app lives in; only macOS has such.
    pub fn at_start(adoption: Adoption, data: Option<PathBuf>, applications: &[PathBuf]) -> Self {
        let there = applications
            .iter()
            .any(|folder| folder.join(format!("{OLD_NAME}.app")).is_dir());
        // Taken away as it is read: it counts for one start.
        let asked = data
            .as_ref()
            .is_some_and(|data| fs::remove_file(data.join(SHOW_ONCE)).is_ok());
        let answer_tried = asked || matches!(adoption, Adoption::Switched | Adoption::Switching);
        let open = !matches!(
            adoption,
            Adoption::Nothing | Adoption::Done | Adoption::Switched
        );
        // Asked before this run can write settings of its own.
        let missing_settings = data
            .as_deref()
            .filter(|_| adoption == Adoption::Switching)
            .map_or_else(Vec::new, config::missing_settings);
        Self {
            answer_tried,
            missing_settings,
            mention: data
                .as_ref()
                .filter(|_| there)
                .map(|data| data.join(OLD_APP_TOLD)),
            data,
            settings: Mutex::new(open.then_some(adoption)),
            mentioned: AtomicBool::new(false),
        }
    }

    fn settings(&self) -> std::sync::MutexGuard<'_, Option<Adoption>> {
        self.settings.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn dto(&self) -> CarryOverDto {
        let settings = self.settings().as_ref().and_then(|open| match open {
            Adoption::Incomplete(unfinished) if unfinished.marked => Some(SettingsState::Pending),
            Adoption::Incomplete(_) => Some(SettingsState::Unmarked),
            Adoption::Ask => Some(SettingsState::Ask),
            Adoption::Switching => Some(SettingsState::Switching),
            Adoption::Nothing | Adoption::Done | Adoption::Switched => None,
        });
        let switching = settings == Some(SettingsState::Switching);
        CarryOverDto {
            old_name: OLD_NAME,
            settings,
            // Looked up each time: the person may have put a file back meanwhile.
            missing_copies: self
                .data
                .as_deref()
                .filter(|_| switching)
                .and_then(|data| config::missing_copies(data).ok())
                .unwrap_or_default()
                .iter()
                .filter_map(|copy| copy.file_name())
                .map(|name| name.to_string_lossy().into_owned())
                .collect(),
            missing_settings: self
                .missing_settings
                .iter()
                .filter(|_| switching)
                .map(|path| path.display().to_string())
                .collect(),
            kept_folder: self.data.as_deref().map_or_else(String::new, |data| {
                config::kept_folder(data).display().to_string()
            }),
            old_app_installed: !self.mentioned.load(Ordering::Relaxed)
                && self.mention.as_ref().is_some_and(|told| !told.exists()),
        }
    }

    /// Switches "start with the computer" through `switch` and notes that the person chose. An
    /// entry that is off may simply not be there, so it cannot tell a choice from none. An "off" is
    /// noted even when the system refuses it: the earlier app's entry must not undo it later.
    pub fn switch_startup<E>(
        &self,
        enabled: bool,
        switch: impl FnOnce(bool) -> Result<(), E>,
    ) -> Result<(), E> {
        let result = switch(enabled);
        if let Some(data) = self.data.as_ref().filter(|_| result.is_ok() || !enabled) {
            let _ = fs::create_dir_all(data);
            let _ = fs::write(data.join(STARTUP_CHOSEN), "chosen");
        }
        result
    }

    fn startup_chosen(&self) -> bool {
        self.data
            .as_ref()
            .is_some_and(|data| data.join(STARTUP_CHOSEN).exists())
    }

    /// A start with Windows stays in the tray, unless it is the one that carried out the person's
    /// answer, or could not: after "Use Kivori settings" the app restarts with the same arguments.
    pub fn starts_hidden(&self, args: impl IntoIterator<Item = String>) -> bool {
        crate::window_lifecycle::launched_at_login(args) && !self.answer_tried
    }

    /// The notice was closed.
    fn dismiss(&self) {
        let open = self.settings().take();
        if let (Some(Adoption::Incomplete(unfinished)), Some(data)) = (open, &self.data) {
            // Once more, for a start that could not write it.
            config::note_unfinished(data, &unfinished);
        }
        self.mentioned.store(true, Ordering::Relaxed);
        if let Some(told) = &self.mention {
            // Not written: the person is told once more, which does no harm.
            let _ = told.parent().map(fs::create_dir_all);
            let _ = fs::write(told, OLD_NAME);
        }
    }

    /// "Don't try again": what this app has stays, and no later start copies or asks. Returns
    /// whether the app has to restart, because a half swap was put back under it. While a copy it
    /// needs is missing nothing is noted and everything stays open: a restart could not succeed.
    fn forget(&self) -> io::Result<bool> {
        let mut open = self.settings();
        let mut restart = false;
        if let (Some(Adoption::Incomplete(_) | Adoption::Switching), Some(data)) =
            (open.as_ref(), &self.data)
        {
            if !config::missing_copies(data)?.is_empty() {
                return Ok(false);
            }
            config::keep_own_settings(data)?;
            restart = true;
            // The marker is handled before the next start reads settings. This run does not undo
            // files or save settings over the person's copy.
            let _ = fs::write(data.join(SHOW_ONCE), OLD_NAME);
            *open = None;
        }
        Ok(restart)
    }

    /// "Keep my current settings", the way out when a copy is gone: the carry-over ends with
    /// things as they are. Nothing restarts, and nothing asks or is put back later.
    fn keep_current(&self) -> io::Result<()> {
        let mut open = self.settings();
        if let (Some(Adoption::Switching), Some(data)) = (open.as_ref(), &self.data) {
            config::keep_settings_as_they_are(data)?;
            *open = None;
        }
        Ok(())
    }

    /// The answer to which settings to use; `None` asks again at the next start. Returns whether
    /// the app has to restart to load the answer.
    fn choose(&self, use_earlier: Option<bool>) -> io::Result<bool> {
        let mut open = self.settings();
        let (Some(Adoption::Ask), Some(data)) = (open.as_ref(), &self.data) else {
            return Ok(false);
        };
        match use_earlier {
            Some(true) => config::use_earlier_settings(data)?,
            Some(false) => {
                // No swap can be under way while the question is open.
                config::keep_own_settings(data)?;
            }
            None => {}
        }
        *open = None;
        Ok(use_earlier == Some(true))
    }
}

#[tauri::command]
pub fn get_carry_over(carry_over: State<'_, CarryOver>) -> CarryOverDto {
    carry_over.dto()
}

#[tauri::command]
pub fn dismiss_carry_over(carry_over: State<'_, CarryOver>) {
    carry_over.dismiss();
}

#[tauri::command]
pub fn forget_earlier_settings<R: Runtime>(
    app: AppHandle<R>,
    carry_over: State<'_, CarryOver>,
) -> Result<CarryOverDto, String> {
    if carry_over.forget().map_err(|_| "not saved".to_string())? {
        app.request_restart();
    }
    Ok(carry_over.dto())
}

#[tauri::command]
pub fn keep_current_settings(carry_over: State<'_, CarryOver>) -> Result<CarryOverDto, String> {
    carry_over
        .keep_current()
        .map_err(|_| "not saved".to_string())?;
    Ok(carry_over.dto())
}

#[tauri::command]
pub fn choose_settings<R: Runtime>(
    app: AppHandle<R>,
    carry_over: State<'_, CarryOver>,
    use_earlier: Option<bool>,
) -> Result<(), String> {
    if carry_over
        .choose(use_earlier)
        .map_err(|_| "not saved".to_string())?
    {
        // Through the event loop, so that the app shuts down as on any exit.
        app.request_restart();
    }
    Ok(())
}

/// One launch-at-login entry. `Err` is an entry that could not be read, which is not one that is off.
trait Entry {
    fn enabled(&self) -> Result<bool, ()>;
    /// Whether there is an entry at all. Windows keeps one that was switched off in its settings.
    fn there(&self) -> Result<bool, ()> {
        self.enabled()
    }
    fn enable(&self) -> bool;
    fn remove(&self) -> bool;
    fn remove_approval(&self) {}
}

impl Entry for AutoLaunch {
    fn enabled(&self) -> Result<bool, ()> {
        self.is_enabled().map_err(drop)
    }
    fn enable(&self) -> bool {
        AutoLaunch::enable(self).is_ok()
    }
    fn remove(&self) -> bool {
        self.disable().is_ok()
    }
    #[cfg(windows)]
    fn remove_approval(&self) {
        use windows::core::w;
        use windows::Win32::System::Registry::{RegDeleteKeyValueW, HKEY_CURRENT_USER};

        // The Windows startup toggle outlives auto-launch's Run value.
        let _ = unsafe {
            RegDeleteKeyValueW(
                HKEY_CURRENT_USER,
                w!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run"),
                w!("Kivori"),
            )
        };
    }
}

/// Gives the new name its entry when the old one was on, then removes the old one. An entry switched
/// off stays off, and what the person already chose for the new name, on or off, is left as it is:
/// `chosen` in this app, or an entry that is there. One that cannot be read, or a failed switch-on,
/// keeps the old one for the next start.
fn move_entry(old: &impl Entry, new: &impl Entry, chosen: bool) {
    let (Ok(was_on), Ok(there)) = (old.enabled(), new.there()) else {
        return;
    };
    if (!was_on || chosen || there || new.enable()) && old.remove() {
        old.remove_approval();
    }
}

/// Whether Windows starts something under `name`, switched off in its settings or not.
#[cfg(windows)]
fn run_value_exists(name: &str) -> Result<bool, ()> {
    use windows::core::{w, HSTRING};
    use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
    use windows::Win32::System::Registry::{
        RegGetValueW, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_ANY,
    };

    let name = HSTRING::from(name);
    for root in [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE] {
        // SAFETY: both strings end in a zero and outlive the call, and no value is asked for.
        let result = unsafe {
            RegGetValueW(
                root,
                w!(r"Software\Microsoft\Windows\CurrentVersion\Run"),
                &name,
                RRF_RT_ANY,
                None,
                None,
                None,
            )
        };
        match result {
            ERROR_SUCCESS => return Ok(true),
            ERROR_FILE_NOT_FOUND => {}
            _ => return Err(()),
        }
    }
    Ok(false)
}

/// Whether Kivori is still installed beside this app (a test build run by hand): then its entry is
/// its own.
fn earlier_app_installed() -> bool {
    cfg!(windows)
        && std::env::var_os("LOCALAPPDATA").is_some_and(|local| {
            std::path::Path::new(&local)
                .join(OLD_NAME)
                .join("kivori-desktop.exe")
                .exists()
        })
}

struct Current<'a, R: Runtime>(&'a AppHandle<R>);

impl<R: Runtime> Entry for Current<'_, R> {
    fn enabled(&self) -> Result<bool, ()> {
        self.0.autolaunch().is_enabled().map_err(drop)
    }
    /// The start plugin names the entry after the app.
    #[cfg(windows)]
    fn there(&self) -> Result<bool, ()> {
        run_value_exists(&self.0.package_info().name)
    }
    fn enable(&self) -> bool {
        self.0.autolaunch().enable().is_ok()
    }
    fn remove(&self) -> bool {
        false
    }
}

pub fn carry_over_autostart<R: Runtime>(app: &AppHandle<R>) {
    // A development build must never touch the person's entries.
    if cfg!(debug_assertions) || earlier_app_installed() {
        return;
    }
    let Ok(program) = std::env::current_exe() else {
        return;
    };
    let old = AutoLaunchBuilder::new()
        .set_app_name(OLD_NAME)
        .set_app_path(&program.to_string_lossy())
        .set_macos_launch_mode(MacOSLaunchMode::LaunchAgent)
        .build();
    if let Ok(old) = old {
        let chosen = app.state::<CarryOver>().startup_chosen();
        move_entry(&old, &Current(app), chosen);
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    #[test]
    fn an_extension_of_an_app_image_is_left_alone_while_the_app_is_closed() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir
            .path()
            .join("gnome-shell/extensions")
            .join(OLD_EXTENSION);
        fs::create_dir_all(&folder).unwrap();
        let trusted = r#"{"executable":"/tmp/.mount_KivoriAb12/usr/bin/kivori-desktop"}"#;
        fs::write(folder.join("trusted.json"), trusted).unwrap();
        assert!(!remove_old_extension(dir.path(), |_| panic!(
            "switched off"
        )));
        assert!(folder.join("trusted.json").is_file());
    }

    #[test]
    fn the_old_extension_goes_only_when_the_old_app_installed_it_and_is_gone() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir
            .path()
            .join("gnome-shell/extensions")
            .join(OLD_EXTENSION);
        let program = dir.path().join("kivori-desktop");
        let trusted = serde_json::json!({ "executable": program }).to_string();
        let mut disabled = Vec::new();
        let mut remove =
            || remove_old_extension(dir.path(), |uuid| disabled.push(uuid.to_string()));

        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("extension.js"), "theirs").unwrap();
        assert!(!remove(), "put there by someone else");

        fs::write(folder.join("trusted.json"), trusted).unwrap();
        fs::write(&program, "app").unwrap();
        assert!(!remove(), "the old app is still installed");
        assert!(folder.join("extension.js").is_file());

        fs::remove_file(&program).unwrap();
        assert!(remove());
        assert!(!folder.exists());
        assert!(!remove());
        assert_eq!(disabled, [OLD_EXTENSION]);
    }

    struct Fake {
        on: Cell<bool>,
        there: Cell<bool>,
        approval: Cell<bool>,
        unreadable: Cell<bool>,
        refuses: bool,
        refuses_removal: bool,
    }

    impl Fake {
        fn new(there: bool, on: bool) -> Self {
            Self {
                on: Cell::new(on),
                there: Cell::new(there),
                approval: Cell::new(there),
                unreadable: Cell::new(false),
                refuses: false,
                refuses_removal: false,
            }
        }
    }

    impl Entry for Fake {
        fn enabled(&self) -> Result<bool, ()> {
            Ok(self.there()? && self.on.get())
        }
        fn there(&self) -> Result<bool, ()> {
            if self.unreadable.get() {
                return Err(());
            }
            Ok(self.there.get())
        }
        fn enable(&self) -> bool {
            if !self.refuses {
                self.there.set(true);
                self.on.set(true);
            }
            !self.refuses
        }
        fn remove(&self) -> bool {
            if self.refuses_removal {
                return false;
            }
            self.there.set(false);
            true
        }
        fn remove_approval(&self) {
            assert!(!self.there.get(), "the Run value must go first");
            self.approval.set(false);
        }
    }

    #[test]
    fn the_old_mac_app_is_mentioned_until_the_notice_is_closed() {
        let root = tempfile::tempdir().unwrap();
        let (data, applications) = (root.path().join("data"), root.path().join("Applications"));
        let folders = [applications.clone()];
        let at = || CarryOver::at_start(Adoption::Nothing, Some(data.clone()), &folders);
        assert!(!at().dto().old_app_installed);

        fs::create_dir_all(applications.join("Kivori.app")).unwrap();
        let first = at();
        assert!(first.dto().old_app_installed);
        first.dismiss();
        assert!(!first.dto().old_app_installed);
        assert!(!at().dto().old_app_installed);
    }

    /// A data folder whose first copy of the earlier settings did not finish: the earlier
    /// `config.json` is there, and this app has written one of its own.
    fn conflict() -> (tempfile::TempDir, PathBuf) {
        let root = tempfile::tempdir().unwrap();
        let data = root.path().join("id.cunilab.solmarin");
        let old = root.path().join("id.cunilab.kivori");
        fs::create_dir_all(&data).unwrap();
        fs::create_dir_all(&old).unwrap();
        fs::write(old.join("config.json"), b"earlier").unwrap();
        fs::write(
            data.join("adopting-from.txt"),
            "id.cunilab.kivori\nconfig.json",
        )
        .unwrap();
        fs::write(data.join("config.json"), b"own").unwrap();
        assert_eq!(config::adopt_earlier_config(&data), Adoption::Ask);
        (root, data)
    }

    fn state_of(data: &Path, adoption: Adoption) -> CarryOver {
        CarryOver::at_start(adoption, Some(data.to_path_buf()), &[])
    }

    #[test]
    fn a_question_closed_without_an_answer_comes_back_at_the_next_start() {
        let (_root, data) = conflict();
        let run = state_of(&data, Adoption::Ask);
        assert_eq!(run.dto().settings, Some(SettingsState::Ask));
        assert!(run.dto().kept_folder.ends_with("before-Kivori"));
        assert!(!run.choose(None).unwrap());
        // Not again in this run, though the screen that shows it is built anew.
        assert_eq!(run.dto().settings, None);
        assert_eq!(config::adopt_earlier_config(&data), Adoption::Ask);
    }

    #[test]
    fn each_answer_is_asked_for_once_and_carried_out() {
        for use_earlier in [false, true] {
            let (_root, data) = conflict();
            let run = state_of(&data, Adoption::Ask);
            assert_eq!(run.choose(Some(use_earlier)).unwrap(), use_earlier);
            assert_eq!(run.dto().settings, None);
            let next = config::adopt_earlier_config(&data);
            let now = fs::read(data.join("config.json")).unwrap();
            if use_earlier {
                assert_eq!((next, now), (Adoption::Switched, b"earlier".to_vec()));
            } else {
                assert_eq!((next, now), (Adoption::Nothing, b"own".to_vec()));
            }
            assert_eq!(config::adopt_earlier_config(&data), Adoption::Nothing);
        }
    }

    #[test]
    fn a_start_with_windows_shows_the_window_when_it_dealt_with_the_answer() {
        let at_login = || ["app".to_owned(), "--autostart".to_owned()];
        let (_root, data) = conflict();
        for adoption in [Adoption::Switched, Adoption::Switching] {
            let run = state_of(&data, adoption.clone());
            assert!(!run.starts_hidden(at_login()), "{adoption:?}");
        }
        for adoption in [Adoption::Nothing, Adoption::Done, Adoption::Ask] {
            let run = state_of(&data, adoption.clone());
            assert!(run.starts_hidden(at_login()), "{adoption:?}");
            assert!(!run.starts_hidden(["app".to_owned()]), "{adoption:?}");
        }
    }

    #[test]
    fn keep_own_marker_writes_no_files_and_next_start_finishes_for_person() {
        let (_root, data) = conflict();
        fs::write(data.join("config.json"), b"earlier").unwrap();
        fs::create_dir_all(data.join("before-Kivori")).unwrap();
        fs::write(data.join("before-Kivori/config.json"), b"own").unwrap();
        fs::write(
            data.join("use-earlier-settings.txt"),
            "chosen\nconfig.json\tconfig.json",
        )
        .unwrap();
        let run = state_of(&data, Adoption::Switching);
        assert!(run.forget().unwrap());
        assert_eq!(fs::read(data.join("config.json")).unwrap(), b"earlier");
        assert_eq!(config::adopt_earlier_config(&data), Adoption::Nothing);
        assert_eq!(fs::read(data.join("config.json")).unwrap(), b"own");
        assert!(!data.join("keep-own-settings.txt").exists());
    }

    #[test]
    fn keep_own_cannot_request_restart_when_the_note_cannot_be_written() {
        let (_root, data) = conflict();
        fs::create_dir(data.join("keep-own-settings.txt.adopting")).unwrap();
        let adoption = Adoption::Switching;
        let run = state_of(&data, adoption);
        assert!(run.forget().is_err());
        assert_eq!(run.dto().settings, Some(SettingsState::Switching));
        assert!(!data.join(SHOW_ONCE).exists());
        assert!(!data.join("keep-own-settings.txt").exists());
        assert_eq!(fs::read(data.join("config.json")).unwrap(), b"own");
    }

    /// A swap that stopped after `config.json`, and the copy of this app's own one is gone.
    fn copy_missing() -> (tempfile::TempDir, PathBuf) {
        let (root, data) = conflict();
        fs::write(data.join("config.json"), b"earlier").unwrap();
        fs::write(
            data.join("use-earlier-settings.txt"),
            "chosen\nconfig.json\tconfig.json",
        )
        .unwrap();
        (root, data)
    }

    #[test]
    fn a_missing_copy_is_named_and_never_asks_for_a_restart() {
        // Chosen now, and chosen at an earlier start whose note is still there.
        for noted in [false, true] {
            let (_root, data) = copy_missing();
            if noted {
                config::keep_own_settings(&data).unwrap();
            }
            for _ in 0..3 {
                let run = state_of(&data, config::adopt_earlier_config(&data));
                assert_eq!(run.dto().settings, Some(SettingsState::Switching));
                assert_eq!(run.dto().missing_copies, ["config.json"]);
                assert!(run.dto().missing_settings.is_empty());
                assert!(!run.forget().unwrap(), "a restart could not succeed");
                assert_eq!(run.dto().settings, Some(SettingsState::Switching));
                assert!(!data.join(SHOW_ONCE).exists());
                assert_eq!(data.join("keep-own-settings.txt").exists(), noted);
                assert!(data.join("use-earlier-settings.txt").exists());
                assert_eq!(fs::read(data.join("config.json")).unwrap(), b"earlier");
            }
        }
    }

    #[test]
    fn the_same_button_works_once_the_copy_is_back() {
        let (_root, data) = copy_missing();
        let run = state_of(&data, config::adopt_earlier_config(&data));
        assert!(!run.forget().unwrap());
        fs::create_dir_all(data.join("before-Kivori")).unwrap();
        fs::write(data.join("before-Kivori/config.json"), b"own").unwrap();
        assert!(run.dto().missing_copies.is_empty());
        assert!(run.forget().unwrap());
        assert_eq!(config::adopt_earlier_config(&data), Adoption::Nothing);
        assert_eq!(fs::read(data.join("config.json")).unwrap(), b"own");
    }

    #[test]
    fn settings_that_are_gone_too_are_named_though_this_run_writes_new_ones() {
        let (_root, data) = copy_missing();
        let live = data.join("config.json");
        fs::remove_file(&live).unwrap();
        let run = state_of(&data, config::adopt_earlier_config(&data));
        fs::write(&live, b"defaults").unwrap();
        assert_eq!(run.dto().missing_copies, ["config.json"]);
        assert_eq!(run.dto().missing_settings, [live.display().to_string()]);
    }

    #[test]
    fn settings_that_are_gone_are_still_said_to_be_after_a_run_wrote_new_ones() {
        let (_root, data) = copy_missing();
        let live = data.join("config.json");
        fs::remove_file(&live).unwrap();
        let first = state_of(&data, config::adopt_earlier_config(&data));
        assert_eq!(first.dto().missing_settings, [live.display().to_string()]);
        // That run saves a setting, and so makes the file anew.
        fs::write(&live, b"defaults").unwrap();
        // Closing the card ends nothing.
        first.dismiss();
        for _ in 0..2 {
            let run = state_of(&data, config::adopt_earlier_config(&data));
            assert_eq!(run.dto().missing_copies, ["config.json"]);
            assert_eq!(run.dto().missing_settings, [live.display().to_string()]);
        }
    }

    #[test]
    fn settings_that_are_gone_are_no_longer_said_to_be_once_they_are_back() {
        let (_root, data) = copy_missing();
        let live = data.join("config.json");
        fs::remove_file(&live).unwrap();
        let first = state_of(&data, config::adopt_earlier_config(&data));
        assert!(!first.dto().missing_settings.is_empty());
        fs::write(&live, b"defaults").unwrap();
        // The copy returns, and the next start finishes the switch with it.
        fs::create_dir_all(data.join("before-Kivori")).unwrap();
        fs::write(data.join("before-Kivori/config.json"), b"own").unwrap();
        assert_eq!(config::adopt_earlier_config(&data), Adoption::Switched);
        assert!(!data.join("settings-gone.txt").exists());
    }

    #[test]
    fn keeping_the_current_settings_ends_the_card_for_good() {
        // Chosen now, and with a "Don't try again" from an earlier start still waiting.
        for noted in [false, true] {
            let (_root, data) = copy_missing();
            fs::write(data.join("config.json"), b"defaults-and-more").unwrap();
            fs::create_dir_all(data.join("before-Kivori")).unwrap();
            fs::write(data.join("before-Kivori/usage-display.json"), b"a copy").unwrap();
            // An earlier file that was still waiting for its place stays as well.
            fs::write(data.join("ai-accounts.json.swapping"), b"waiting").unwrap();
            if noted {
                config::keep_own_settings(&data).unwrap();
            }
            let run = state_of(&data, config::adopt_earlier_config(&data));
            assert_eq!(run.dto().missing_copies, ["config.json"]);

            run.keep_current().unwrap();
            assert_eq!(run.dto().settings, None, "{noted}");
            assert!(!data.join(SHOW_ONCE).exists(), "no restart is asked for");
            let unchanged = || {
                assert_eq!(
                    fs::read(data.join("config.json")).unwrap(),
                    b"defaults-and-more"
                );
                assert_eq!(
                    fs::read(data.join("before-Kivori/usage-display.json")).unwrap(),
                    b"a copy"
                );
                assert_eq!(
                    fs::read(data.join("ai-accounts.json.swapping")).unwrap(),
                    b"waiting"
                );
            };
            unchanged();
            for _ in 0..3 {
                let run = state_of(&data, config::adopt_earlier_config(&data));
                assert_eq!(run.dto().settings, None, "{noted}");
                assert!(run.dto().missing_settings.is_empty());
                assert!(run.starts_hidden(["--autostart".to_owned()]));
                unchanged();
            }
            // The missing file returns: nothing is put back by itself.
            fs::write(data.join("before-Kivori/config.json"), b"own").unwrap();
            assert_eq!(config::adopt_earlier_config(&data), Adoption::Nothing);
            unchanged();
            assert_eq!(
                fs::read(data.join("before-Kivori/config.json")).unwrap(),
                b"own"
            );
        }
    }

    #[test]
    fn keeping_the_current_settings_that_cannot_be_saved_leaves_the_card_open() {
        let (_root, data) = copy_missing();
        fs::create_dir(data.join("adopted-from.txt.adopting")).unwrap();
        let run = state_of(&data, config::adopt_earlier_config(&data));
        assert!(run.keep_current().is_err());
        assert_eq!(run.dto().settings, Some(SettingsState::Switching));
        let next = state_of(&data, config::adopt_earlier_config(&data));
        assert_eq!(next.dto().missing_copies, ["config.json"]);
    }

    #[test]
    fn a_copy_that_cannot_be_read_counts_as_an_error_not_as_missing() {
        let (_root, data) = copy_missing();
        // A folder where the copy belongs: there, and not readable.
        fs::create_dir_all(data.join("before-Kivori/config.json")).unwrap();
        for _ in 0..2 {
            let run = state_of(&data, config::adopt_earlier_config(&data));
            assert_eq!(run.dto().settings, Some(SettingsState::Switching));
            assert!(run.dto().missing_copies.is_empty());
            assert!(run.forget().is_err());
            assert_eq!(run.dto().settings, Some(SettingsState::Switching));
            assert!(!data.join("keep-own-settings.txt").exists());
            assert_eq!(fs::read(data.join("config.json")).unwrap(), b"earlier");
        }
    }

    #[test]
    fn ending_a_half_swap_restarts_and_the_next_start_shows_the_window() {
        let at_login = || ["--autostart".to_owned()];
        let (_root, data) = conflict();
        // A swap that stopped after `config.json`: the earlier one is here, this app's is kept.
        fs::write(data.join("config.json"), b"earlier").unwrap();
        fs::create_dir_all(data.join("before-Kivori")).unwrap();
        fs::write(data.join("before-Kivori/config.json"), b"own").unwrap();
        fs::write(
            data.join("use-earlier-settings.txt"),
            "chosen\nconfig.json\tconfig.json",
        )
        .unwrap();
        assert!(state_of(&data, Adoption::Switching).forget().unwrap());
        assert_eq!(fs::read(data.join("config.json")).unwrap(), b"earlier");
        assert_eq!(config::adopt_earlier_config(&data), Adoption::Nothing);
        assert_eq!(fs::read(data.join("config.json")).unwrap(), b"own");

        assert!(!state_of(&data, Adoption::Nothing).starts_hidden(at_login()));
        assert!(state_of(&data, Adoption::Nothing).starts_hidden(at_login()));
    }

    #[test]
    fn an_answer_only_counts_while_the_question_is_open() {
        let (_root, data) = conflict();
        let run = state_of(&data, Adoption::Switching);
        assert!(!run.choose(Some(true)).unwrap());
        assert!(!data.join("use-earlier-settings.txt").exists());
    }

    #[test]
    fn the_notice_is_shown_once_a_run_and_dont_try_again_ends_it_for_good() {
        let (_root, data) = conflict();
        let run = state_of(&data, Adoption::Switching);
        assert_eq!(run.dto().settings, Some(SettingsState::Switching));
        run.dismiss();
        assert_eq!(run.dto().settings, None);

        let run = state_of(&data, Adoption::Switching);
        assert!(run.forget().unwrap());
        assert_eq!(run.dto().settings, None);
        assert_eq!(config::adopt_earlier_config(&data), Adoption::Nothing);
        assert_eq!(fs::read(data.join("config.json")).unwrap(), b"own");
    }

    #[test]
    fn an_entry_that_was_on_moves_to_the_new_name_once() {
        let (old, new) = (Fake::new(true, true), Fake::new(false, false));
        move_entry(&old, &new, false);
        move_entry(&old, &new, false);
        assert!(new.enabled().unwrap() && !old.there.get());
        assert!(!old.approval.get());
    }

    #[test]
    fn an_entry_that_was_off_or_missing_switches_nothing_on() {
        for there in [true, false] {
            let (old, new) = (Fake::new(there, false), Fake::new(false, false));
            move_entry(&old, &new, false);
            assert!(!new.there.get() && !old.there.get());
            assert!(!old.approval.get());
        }
    }

    #[test]
    fn a_disabled_entry_keeps_its_approval_if_its_run_value_cannot_be_removed() {
        let old = Fake {
            refuses_removal: true,
            ..Fake::new(true, false)
        };
        let new = Fake::new(false, false);
        move_entry(&old, &new, false);
        assert!(old.there.get() && old.approval.get());
        assert!(!new.there.get());
    }

    #[test]
    fn the_old_entry_stays_while_the_new_one_cannot_be_written() {
        let old = Fake::new(true, true);
        let new = Fake {
            refuses: true,
            ..Fake::new(false, false)
        };
        move_entry(&old, &new, false);
        assert!(old.enabled().unwrap());
    }

    #[test]
    fn with_both_entries_there_the_new_one_wins_on_or_off() {
        for (old_on, new_on) in [(true, true), (true, false), (false, true), (false, false)] {
            let (old, new) = (Fake::new(true, old_on), Fake::new(true, new_on));
            move_entry(&old, &new, false);
            let when = format!("old {old_on}, new {new_on}");
            assert_eq!(new.enabled(), Ok(new_on), "{when}");
            assert!(new.there.get(), "{when}");
            assert!(!old.there.get() && !old.approval.get(), "{when}");
        }
    }

    #[test]
    fn a_start_switched_off_in_this_app_is_not_switched_on_by_the_old_entry() {
        // Switching it off here takes the entry away, so only the note tells.
        let (old, new) = (Fake::new(true, true), Fake::new(false, false));
        move_entry(&old, &new, true);
        assert!(!new.there.get() && !old.there.get());
    }

    #[test]
    fn switching_it_in_this_app_is_noted_so_that_the_old_entry_cannot_undo_it() {
        // Finishing the setup with "off" while the old entry is still there, and the system
        // refusing it: either way the old entry must not switch it on at the next start.
        for refused in [false, true] {
            let root = tempfile::tempdir().unwrap();
            let data = root.path().join("data");
            let run = || state_of(&data, Adoption::Nothing);
            assert!(!run().startup_chosen());

            let answer = run().switch_startup(false, |on| {
                assert!(!on);
                if refused {
                    Err(())
                } else {
                    Ok(())
                }
            });
            assert_eq!(answer.is_err(), refused);

            let (old, new) = (Fake::new(true, true), Fake::new(false, false));
            move_entry(&old, &new, run().startup_chosen());
            assert!(!new.there.get() && !old.there.get(), "{refused}");
        }
    }

    #[test]
    fn an_on_that_the_system_refuses_is_not_noted() {
        let root = tempfile::tempdir().unwrap();
        let run = state_of(root.path(), Adoption::Nothing);
        assert!(run.switch_startup(true, |_| Err(())).is_err());
        assert!(!run.startup_chosen());
        assert!(run.switch_startup(true, |_| Ok::<(), ()>(())).is_ok());
        assert!(run.startup_chosen());
    }

    #[test]
    fn an_entry_that_cannot_be_read_is_left_for_the_next_start() {
        for old_is_held in [true, false] {
            let (old, new) = (Fake::new(true, true), Fake::new(false, false));
            let held = if old_is_held { &old } else { &new };
            held.unreadable.set(true);
            move_entry(&old, &new, false);
            assert!(old.there.get() && old.approval.get(), "{old_is_held}");
            assert!(!new.there.get(), "{old_is_held}");

            held.unreadable.set(false);
            move_entry(&old, &new, false);
            assert_eq!(new.enabled(), Ok(true), "{old_is_held}");
            assert!(!old.there.get(), "{old_is_held}");
        }
    }
}
