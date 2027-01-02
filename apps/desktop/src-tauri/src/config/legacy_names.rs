//! Carry-over from the app's earlier names. Every old word the app still has to read is here (or in
//! the other `legacy_names` files), so the rename script and the name check leave it alone.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

use serde_json::Value;

/// App identifiers used before, newest first; each one's data folder sits beside the current one.
/// `id.cunilab.kivori` until the rename to Solmarin, `id.immer.kivori` until 2026-10-30.
pub const EARLIER_IDENTIFIERS: [&str; 2] = ["id.cunilab.kivori", "id.immer.kivori"];

const CONFIG_FILE: &str = "config.json";
/// The files that hold what the person chose. Each one is brought over on its own.
const SETTINGS_FILES: [&str; 5] = [
    CONFIG_FILE,
    "usage-display.json",
    "device-selection.json",
    "ai-accounts.json",
    "ai-accounts-extra.json",
];
/// Written into the new folder once everything is over, so that it happens once.
const ADOPTED_MARKER: &str = "adopted-from.txt";
/// Names the earlier folder while its settings come over, then the settings files whose version
/// here is not the earlier one. A start that finds it goes on.
const PENDING_MARKER: &str = "adopting-from.txt";
/// The person chose the earlier settings; the next start puts them in place. A swap notes here what
/// it is replacing, and removes the file as soon as it has succeeded.
const CHOSEN_MARKER: &str = "use-earlier-settings.txt";
const CHOSEN: &[u8] = b"chosen";
/// The person chose to keep this app's settings. The next start restores an interrupted
/// earlier-settings swap before it reads or serves settings.
const KEEP_OWN_MARKER: &str = "keep-own-settings.txt";
/// The settings that were found gone while a swap was half done, by name. A later run has written
/// files of its own by then, and they must not pass for the person's.
const GONE_MARKER: &str = "settings-gone.txt";
/// A new settings file that waits for the others before it takes its place.
const STAGED: &str = ".swapping";
/// Where settings of this app are kept before earlier ones take their place.
const KEPT: &str = "before-Kivori";
/// Belongs to the run that wrote it, not to the person.
const RUNTIME_FILES: [&str; 1] = ["ai-endpoint.json"];
/// The webview's own storage (theme, developer mode, Asa's personality): Windows, then Linux.
/// The rest of the webview folder is cache. macOS keeps it elsewhere, see [`webview_places`].
const WEBVIEW_STORAGE: [&str; 2] = ["EBWebView/Default/Local Storage", "localstorage"];
/// A file or folder that is still being written.
const TEMPORARY: &str = ".adopting";
/// A scanner or a leftover process may hold a file for a moment.
const ATTEMPTS: u32 = 5;
const WAIT: Duration = Duration::from_millis(if cfg!(test) { 1 } else { 100 });

/// What became of the earlier settings at this start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Adoption {
    /// There was nothing to bring over, or it was done before.
    Nothing,
    /// Everything that was found is in the new folder.
    Done,
    /// A settings file could not be brought over; the next start tries again.
    Incomplete(Unfinished),
    /// Settings of the earlier app and of this one both exist and differ: the person is asked.
    Ask,
    /// This start put the earlier settings in place, as the person had chosen.
    Switched,
    /// The person chose the earlier settings, and they could not all be put in place yet.
    Switching,
}

/// What a later start needs to know.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unfinished {
    identifier: &'static str,
    left: Vec<&'static str>,
    /// Whether the mark is written; without it the next start may not try again.
    pub marked: bool,
}

/// Copies the newest earlier data folder into `dir`, unless `dir` already has settings of its own.
/// The earlier folder is only read. A file that is in `dir` is replaced only after the person chose
/// the earlier settings, and a copy of it is kept first. Each file is written whole or not at all,
/// and a copy that was cut off goes on at the next start. Must run before the first webview exists.
pub fn adopt_earlier_config(dir: &Path) -> Adoption {
    adopt(dir, cfg!(target_os = "macos"), &mut |_| Ok(()))
}

/// Writes the mark again, for a start that could not: without it the next one may not try again.
pub fn note_unfinished(dir: &Path, unfinished: &Unfinished) -> bool {
    let Unfinished {
        identifier, left, ..
    } = unfinished;
    mark(dir, identifier, left, &mut |_| Ok(()))
}

/// Ends the carry-over at the next start, without changing settings while this app is running.
pub fn keep_own_settings(dir: &Path) -> io::Result<()> {
    keep_own(dir, &mut |_| Ok(()))
}

fn keep_own(dir: &Path, step: &mut Step) -> io::Result<()> {
    write_whole(&dir.join(KEEP_OWN_MARKER), b"keep", step)
}

/// Asks the next start to put the earlier settings in place.
pub fn use_earlier_settings(dir: &Path) -> io::Result<()> {
    write_whole(&dir.join(CHOSEN_MARKER), CHOSEN, &mut |_| Ok(()))
}

/// Where this app's settings are kept before earlier ones replace them.
pub fn kept_folder(dir: &Path) -> PathBuf {
    dir.join(KEPT)
}

/// The copies an unfinished swap needs to put this app's settings back and that are not there.
/// Without them the next start can do no more than this one: a restart would be in vain.
pub fn missing_copies(dir: &Path) -> io::Result<Vec<PathBuf>> {
    let step = &mut |_: &Path| Ok(());
    // Put back already: only cleaning is left, and that needs no copy.
    if dir.join(ADOPTED_MARKER).try_exists()? {
        return Ok(Vec::new());
    }
    let mut missing = Vec::new();
    for (_, kept) in under_way(dir, step)? {
        let copy = kept_folder(dir).join(&kept);
        if !kept.is_empty() && read(&copy, step)?.is_none() {
            missing.push(copy);
        }
    }
    Ok(missing)
}

/// The settings files this app should have and does not: the main one, and each one an unfinished
/// swap kept a copy of. The app starts on its defaults without them, so the person is told. Noted
/// when first seen, and reported until the settings are put back or the carry-over ends.
pub fn missing_settings(dir: &Path) -> Vec<PathBuf> {
    let step = &mut |_: &Path| Ok(());
    // Over: put back, or the person ended it.
    if dir.join(ADOPTED_MARKER).try_exists().unwrap_or(false) {
        return Vec::new();
    }
    let replaced = under_way(dir, step).unwrap_or_default();
    let noted = fs::read_to_string(dir.join(GONE_MARKER)).unwrap_or_default();
    let gone: Vec<_> = SETTINGS_FILES
        .into_iter()
        .filter(|name| {
            let expected = *name == CONFIG_FILE
                || replaced
                    .iter()
                    .any(|(file, kept)| file == name && !kept.is_empty());
            noted.lines().any(|line| line == *name)
                // One that cannot even be asked about is there.
                || (expected && !dir.join(name).try_exists().unwrap_or(true))
        })
        .collect();
    let note = gone.join("\n");
    if note != noted {
        // Not written: it is said in this run, and looked for again at the next start.
        let _ = write_whole(&dir.join(GONE_MARKER), note.as_bytes(), step);
    }
    gone.into_iter().map(|name| dir.join(name)).collect()
}

/// Ends the carry-over for good with the settings as they are now. No file is changed and no copy
/// removed: this one mark stops every later start from copying, asking or putting anything back.
pub fn keep_settings_as_they_are(dir: &Path) -> io::Result<()> {
    keep_as_they_are(dir, &mut |_| Ok(()))
}

fn keep_as_they_are(dir: &Path, step: &mut Step) -> io::Result<()> {
    write_whole(&dir.join(ADOPTED_MARKER), b"kept", step)?;
    // A "Don't try again" that is still waiting would clean up after it, and has nothing left to
    // do. Should it stay, the next start finds the mark above and only cleans up.
    let _ = fs::remove_file(dir.join(KEEP_OWN_MARKER));
    Ok(())
}

/// Called before every read and write; the tests fail or stop the copy there.
type Step<'a> = dyn FnMut(&Path) -> io::Result<()> + 'a;

fn adopt(dir: &Path, mac: bool, step: &mut Step) -> Adoption {
    if dir.join(KEEP_OWN_MARKER).exists() {
        return match finish_keep_own(dir, step) {
            Ok(()) => Adoption::Nothing,
            Err(_) => Adoption::Switching,
        };
    }
    if dir.join(ADOPTED_MARKER).exists() {
        return Adoption::Nothing;
    }
    let Some(parent) = dir.parent() else {
        return Adoption::Nothing;
    };
    let (identifier, left, resumed) = match pending(dir, step) {
        Ok(Some((identifier, left))) => (identifier, left, true),
        // The answer is there and what it is about cannot be read: failed, not forgotten.
        Err(_) if dir.join(CHOSEN_MARKER).exists() => return Adoption::Switching,
        // Settings of this app, and no copy under way: they are left alone.
        _ if dir.join(CONFIG_FILE).exists() => return Adoption::Nothing,
        _ => match earlier_identifier(dir, parent, mac) {
            Some(identifier) => (identifier, Vec::new(), false),
            None => return Adoption::Nothing,
        },
    };
    let old = parent.join(identifier);
    if resumed && dir.join(CHOSEN_MARKER).exists() {
        return match switch_to(&old, dir, mac, step) {
            Ok(()) => {
                finish(dir, identifier, step);
                Adoption::Switched
            }
            Err(_) => Adoption::Switching,
        };
    }
    // First, so that a start that is cut off anywhere after this goes on the next time. It names
    // every file that is still to come: a file made here later is then told from a copied one.
    if !resumed {
        let missing: Vec<_> = SETTINGS_FILES
            .into_iter()
            .filter(|name| !dir.join(name).exists())
            .collect();
        if !mark(dir, identifier, &missing, step) {
            return Adoption::Incomplete(Unfinished {
                identifier,
                left: missing,
                marked: false,
            });
        }
    }
    let (mut unread, mut differing) = (Vec::new(), Vec::new());
    for name in SETTINGS_FILES {
        let (from, to) = (old.join(name), dir.join(name));
        if !to.exists() {
            if bring(&from, &to, mac && name == CONFIG_FILE, step).is_err() {
                unread.push(name);
            }
        } else if left.contains(&name) {
            // Made here while the earlier one had not come over.
            match (read(&from, step), fs::read(&to)) {
                (Ok(None), _) => {}
                (Ok(Some(earlier)), Ok(own)) => {
                    if differs(name, &own, &earlier) {
                        differing.push(name);
                    }
                }
                _ => unread.push(name),
            }
        }
    }
    // Nice to have: a backup of an old file, the theme. Neither holds the settings back.
    bring_the_rest(&old, dir, step);
    for (from, to) in webview_places(dir, identifier, mac) {
        bring_storage(&from, &to, step);
    }
    if unread.is_empty() && differing.is_empty() {
        return finish(dir, identifier, step);
    }
    // Asked only when every earlier file can be read, so that either answer can be carried out.
    let ask = unread.is_empty()
        && SETTINGS_FILES
            .iter()
            .all(|name| read(&old.join(name), step).is_ok());
    unread.extend(differing);
    // Should this fail, the mark from before names these files too.
    mark(dir, identifier, &unread, step);
    if ask {
        Adoption::Ask
    } else {
        Adoption::Incomplete(Unfinished {
            identifier,
            left: unread,
            marked: true,
        })
    }
}

/// Everything is over: noted, so that no later start copies or asks again.
fn finish(dir: &Path, identifier: &str, step: &mut Step) -> Adoption {
    if write_whole(&dir.join(ADOPTED_MARKER), identifier.as_bytes(), step).is_ok() {
        forget_marks(dir);
    } else {
        // The next start looks again, and finds nothing left to do.
        mark(dir, identifier, &[], step);
    }
    Adoption::Done
}

fn forget_marks(dir: &Path) {
    let _ = fs::remove_file(dir.join(CHOSEN_MARKER));
    let _ = fs::remove_file(dir.join(PENDING_MARKER));
}

fn finish_keep_own(dir: &Path, step: &mut Step) -> io::Result<()> {
    let finished = dir.join(ADOPTED_MARKER);
    if !finished.try_exists()? {
        undo(None, dir, step)?;
        write_whole(&finished, b"kept", step)?;
    }
    // The final marker makes cleanup resumable without putting settings back a second time.
    for name in SETTINGS_FILES {
        remove(&staged(&dir.join(name)), step)?;
    }
    remove(&dir.join(CHOSEN_MARKER), step)?;
    remove(&dir.join(PENDING_MARKER), step)?;
    remove(&dir.join(KEEP_OWN_MARKER), step)
}

fn mark(dir: &Path, identifier: &str, left: &[&str], step: &mut Step) -> bool {
    let mut text = identifier.to_owned();
    for name in left {
        text.push('\n');
        text.push_str(name);
    }
    write_whole(&dir.join(PENDING_MARKER), text.as_bytes(), step).is_ok()
}

/// The files a swap was replacing when it stopped, each with the name its copy is kept under; empty
/// for a file that was not there.
type Replaced = Vec<(&'static str, String)>;

/// Puts the earlier settings in place of this app's, all of them or none, and keeps a copy of every
/// file it replaces. A file the earlier app did not have stays as it is.
fn switch_to(old: &Path, dir: &Path, mac: bool, step: &mut Step) -> io::Result<()> {
    // What an earlier try left half done goes back first.
    undo(Some(old), dir, step)?;
    // Everything is read before anything changes.
    let mut changes = Vec::new();
    for name in SETTINGS_FILES {
        let Some(earlier) = read(&old.join(name), step)? else {
            continue;
        };
        let earlier = as_copied(earlier, mac && name == CONFIG_FILE);
        let own = read(&dir.join(name), step)?;
        if own.as_ref() != Some(&earlier) {
            changes.push((name, earlier, own));
        }
    }
    let swapped = swap(dir, &changes, step);
    // The waiting files go only once nothing is half done: they tell which were never replaced.
    if swapped.is_err() && undo(Some(old), dir, step).is_ok() {
        for (name, ..) in &changes {
            let _ = fs::remove_file(staged(&dir.join(name)));
        }
    }
    swapped
}

type Change = (&'static str, Vec<u8>, Option<Vec<u8>>);

fn swap(dir: &Path, changes: &[Change], step: &mut Step) -> io::Result<()> {
    // Every copy and every new file is written before the first file is replaced, so that a full
    // disk stops the swap here.
    let mut noted = CHOSEN.to_vec();
    for (name, earlier, own) in changes {
        let kept = match own {
            Some(own) => keep(&kept_folder(dir), name, own, step)?,
            None => String::new(),
        };
        let waiting = staged(&dir.join(name));
        step(&waiting)?;
        write_flushed(&waiting, earlier)?;
        noted.extend(format!("\n{name}\t{kept}").into_bytes());
    }
    write_whole(&dir.join(CHOSEN_MARKER), &noted, step)?;
    for (name, ..) in changes {
        let to = dir.join(name);
        rename(&staged(&to), &to, step)?;
    }
    // The answer is spent, before anything else can fail: a later change is never swapped away.
    remove(&dir.join(CHOSEN_MARKER), step)
}

/// Undoes a swap that did not finish, if the answer mark names one.
fn undo(old: Option<&Path>, dir: &Path, step: &mut Step) -> io::Result<()> {
    let replaced = under_way(dir, step)?;
    if replaced.is_empty() {
        return Ok(());
    }
    // Check every promised backup before changing a settings file.
    let mut backups = Vec::new();
    for (name, kept) in &replaced {
        let own = if kept.is_empty() {
            None
        } else {
            let path = kept_folder(dir).join(kept);
            Some(read(&path, step)?.ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::NotFound,
                    format!("missing backup: {}", path.display()),
                )
            })?)
        };
        backups.push((name, own));
    }
    for (name, own) in backups {
        let to = dir.join(name);
        // Still waiting under its other name: this one was never replaced.
        if staged(&to).try_exists()? {
            continue;
        }
        let now = read(&to, step)?;
        if now == own {
            continue;
        }
        // Changed since the swap: that version is kept too.
        if let Some(now) = &now {
            let earlier = old.and_then(|old| read(&old.join(name), step).ok().flatten());
            if earlier.is_none_or(|earlier| differs(name, now, &earlier)) {
                keep(&kept_folder(dir), name, now, step)?;
            }
        }
        match own {
            Some(bytes) => write_whole(&to, &bytes, step)?,
            None => remove(&to, step)?,
        }
    }
    write_whole(&dir.join(CHOSEN_MARKER), CHOSEN, step)?;
    // Put back: what was gone is there again.
    let _ = fs::remove_file(dir.join(GONE_MARKER));
    for (name, _) in &replaced {
        let _ = fs::remove_file(staged(&dir.join(name)));
    }
    Ok(())
}

fn under_way(dir: &Path, step: &mut Step) -> io::Result<Replaced> {
    let noted = read(&dir.join(CHOSEN_MARKER), step)?.unwrap_or_default();
    Ok(String::from_utf8_lossy(&noted)
        .lines()
        .filter_map(|line| {
            let (name, kept) = line.split_once('\t')?;
            let name = SETTINGS_FILES.into_iter().find(|file| *file == name)?;
            Some((name, kept.to_owned()))
        })
        .collect())
}

/// Keeps `bytes` in `folder` under `name`, or a numbered one, and returns which; a kept file is
/// never replaced.
fn keep(folder: &Path, name: &str, bytes: &[u8], step: &mut Step) -> io::Result<String> {
    let (stem, extension) = name.rsplit_once('.').unwrap_or((name, ""));
    for number in 1..100 {
        let kept = if number == 1 {
            name.to_owned()
        } else {
            format!("{stem}-{number}.{extension}")
        };
        let target = folder.join(&kept);
        match fs::read(&target) {
            Ok(there) if there == bytes => return Ok(kept),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                write_whole(&target, bytes, step)?;
                return Ok(kept);
            }
            _ => {}
        }
    }
    Err(io::Error::other("no free name to keep the settings under"))
}

/// Whether two versions of a settings file say different things. Old words and the permission
/// question, which the copy resets, do not count.
fn differs(name: &str, own: &[u8], earlier: &[u8]) -> bool {
    let meaning = |bytes: &[u8]| {
        let mut value: Value = serde_json::from_slice(bytes).ok()?;
        if name == CONFIG_FILE {
            renew_config(&mut value);
            if let Some(onboarding) = value.get_mut("onboarding").and_then(Value::as_object_mut) {
                onboarding.remove("accessibilityAsked");
            }
        } else if let Some(Value::String(product)) = value.get_mut("product") {
            renew_product(product);
        }
        Some(value)
    };
    match (meaning(own), meaning(earlier)) {
        (Some(own), Some(earlier)) => own != earlier,
        _ => own != earlier,
    }
}

/// The folder an earlier start was copying, and what was left of it.
fn pending(dir: &Path, step: &mut Step) -> io::Result<Option<(&'static str, Vec<&'static str>)>> {
    let Some(text) = read(&dir.join(PENDING_MARKER), step)? else {
        return Ok(None);
    };
    let text = String::from_utf8_lossy(&text);
    let mut lines = text.lines();
    let Some(identifier) = lines
        .next()
        .and_then(|named| EARLIER_IDENTIFIERS.into_iter().find(|id| *id == named))
    else {
        return Ok(None);
    };
    let left = lines
        .filter_map(|line| SETTINGS_FILES.into_iter().find(|name| *name == line))
        .collect();
    Ok(Some((identifier, left)))
}

/// The newest earlier folder with settings, else one that only has the webview's storage.
fn earlier_identifier(dir: &Path, parent: &Path, mac: bool) -> Option<&'static str> {
    let has_settings = |id: &&str| {
        SETTINGS_FILES
            .iter()
            // A file that cannot even be asked about counts as there.
            .any(|name| parent.join(id).join(name).try_exists().unwrap_or(true))
    };
    let has_storage = |id: &&str| {
        webview_places(dir, id, mac)
            .iter()
            .any(|(from, _)| from.is_dir())
    };
    EARLIER_IDENTIFIERS
        .into_iter()
        .find(has_settings)
        .or_else(|| EARLIER_IDENTIFIERS.into_iter().find(has_storage))
}

/// Where the webview's storage of `identifier` is, and where this app's belongs.
fn webview_places(dir: &Path, identifier: &str, mac: bool) -> Vec<(PathBuf, PathBuf)> {
    if mac {
        // `~/Library/WebKit/<identifier>`, beside `~/Library/Application Support`.
        let library = dir.parent().and_then(Path::parent);
        return library
            .zip(dir.file_name())
            .map(|(library, own)| {
                let webkit = library.join("WebKit");
                (webkit.join(identifier), webkit.join(own))
            })
            .into_iter()
            .collect();
    }
    let Some(parent) = dir.parent() else {
        return Vec::new();
    };
    WEBVIEW_STORAGE
        .iter()
        .map(|folder| (parent.join(identifier).join(folder), dir.join(folder)))
        .collect()
}

/// A file's bytes, asking again while something holds it; `None` when there is no such file.
fn read(path: &Path, step: &mut Step) -> io::Result<Option<Vec<u8>>> {
    again(|| match step(path).and_then(|()| fs::read(path)) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    })
}

/// Brings one file over, unless the new folder has it already. No file to bring is no failure.
fn bring(from: &Path, to: &Path, ask_again: bool, step: &mut Step) -> io::Result<()> {
    if to.try_exists()? {
        return Ok(());
    }
    match read(from, step)? {
        Some(bytes) => write_whole(to, &as_copied(bytes, ask_again), step),
        None => Ok(()),
    }
}

fn as_copied(bytes: Vec<u8>, ask_again: bool) -> Vec<u8> {
    if ask_again {
        ask_for_the_permission_again(bytes)
    } else {
        bytes
    }
}

fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    name.into()
}

fn temporary(path: &Path) -> PathBuf {
    with_suffix(path, TEMPORARY)
}

fn staged(path: &Path) -> PathBuf {
    with_suffix(path, STAGED)
}

/// Writes under another name, flushes, then renames: the file is there whole or not at all.
fn write_whole(to: &Path, bytes: &[u8], step: &mut Step) -> io::Result<()> {
    let unfinished = temporary(to);
    step(&unfinished)?;
    write_flushed(&unfinished, bytes)?;
    rename(&unfinished, to, step)
}

fn write_flushed(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    let mut file = fs::File::create(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

/// Asked again while a scanner holds the new file, as the app's own save does.
fn rename(from: &Path, to: &Path, step: &mut Step) -> io::Result<()> {
    again(|| step(to).and_then(|()| fs::rename(from, to)))
}

fn remove(path: &Path, step: &mut Step) -> io::Result<()> {
    again(|| match step(path).and_then(|()| fs::remove_file(path)) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    })
}

fn again<T>(mut action: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    let mut attempt = 1;
    loop {
        match action() {
            Err(_) if attempt < ATTEMPTS => {
                attempt += 1;
                thread::sleep(WAIT);
            }
            result => return result,
        }
    }
}

/// Every other file the person might want back. Best effort.
fn bring_the_rest(old: &Path, new: &Path, step: &mut Step) {
    for entry in fs::read_dir(old).into_iter().flatten().flatten() {
        let name = entry.file_name();
        let text = name.to_string_lossy();
        if entry.file_type().is_ok_and(|kind| kind.is_file())
            && !SETTINGS_FILES.contains(&text.as_ref())
            && !RUNTIME_FILES.contains(&text.as_ref())
            && !text.ends_with(".tmp")
        {
            let _ = bring(&entry.path(), &new.join(&name), false, step);
        }
    }
}

/// Copies one storage folder, whole or not at all, and only where this app has none yet: its files
/// are one database and are never mixed with another one's.
fn bring_storage(from: &Path, to: &Path, step: &mut Step) {
    if !from.is_dir() || to.exists() {
        return;
    }
    let unfinished = temporary(to);
    let _ = fs::remove_dir_all(&unfinished);
    let copied = copy_tree(from, &unfinished, step)
        .and_then(|()| step(to))
        .and_then(|()| fs::rename(&unfinished, to));
    if copied.is_err() {
        let _ = fs::remove_dir_all(&unfinished);
    }
}

fn copy_tree(from: &Path, to: &Path, step: &mut Step) -> io::Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_tree(&entry.path(), &target, step)?;
        // The database's lock is held by whoever has it open, and is made again.
        } else if entry.file_type()?.is_file() && entry.file_name() != "LOCK" {
            step(&entry.path())?;
            fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

/// macOS gives the renamed app no Accessibility permission, so the one-time question is due again.
fn ask_for_the_permission_again(bytes: Vec<u8>) -> Vec<u8> {
    let Ok(mut config) = serde_json::from_slice::<Value>(&bytes) else {
        return bytes;
    };
    match config.pointer_mut("/onboarding/accessibilityAsked") {
        Some(asked) if *asked == Value::Bool(true) => *asked = Value::Bool(false),
        _ => return bytes,
    }
    serde_json::to_vec_pretty(&config).unwrap_or(bytes)
}

/// Brings the words of a saved `config.json` up to date, before it is parsed: the character was
/// called the buddy, and the test builds of the usage screen named their section after it.
pub(super) fn renew_config(raw: &mut Value) {
    let Some(fields) = raw.as_object_mut() else {
        return;
    };
    for (old, new) in [("buddy", "asa"), ("buoy", "bobber")] {
        if let Some(value) = fields.remove(old) {
            fields.entry(new).or_insert(value);
        }
    }
    if let Some(display) = fields.get_mut("display").and_then(Value::as_object_mut) {
        for view in ["defaultView", "secondaryView"] {
            if display.get(view).and_then(Value::as_str) == Some("buddy") {
                display.insert(view.into(), Value::from("asa"));
            }
        }
    }
}

/// The product id a saved device selection means today.
pub(super) fn renew_product(id: &mut String) {
    match id.as_str() {
        "pip" => *id = "capstan".into(),
        "buoy" => *id = "bobber".into(),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use std::panic::{catch_unwind, AssertUnwindSafe};
    use std::path::PathBuf;

    use super::*;
    use crate::config::{ConfigStore, View};

    const SAVED: &[u8] = br#"{"version":3,"onboarding":{"completed":true},
        "buddy":{"reactions":false,"intensity":"high"},
        "display":{"defaultView":"buddy","secondaryView":"clock"}}"#;

    fn put(folder: &Path, name: &str, bytes: &[u8]) {
        let path = folder.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }

    /// Every file under `folder` with its bytes.
    fn snapshot(folder: &Path) -> Vec<(PathBuf, Vec<u8>)> {
        let mut files = Vec::new();
        let mut todo = vec![folder.to_path_buf()];
        while let Some(next) = todo.pop() {
            let Ok(entries) = fs::read_dir(next) else {
                continue;
            };
            for entry in entries.map(Result::unwrap) {
                if entry.path().is_dir() {
                    todo.push(entry.path());
                } else {
                    files.push((entry.path(), fs::read(entry.path()).unwrap()));
                }
            }
        }
        files.sort();
        files
    }

    fn folders() -> (tempfile::TempDir, PathBuf, PathBuf, PathBuf) {
        let root = tempfile::tempdir().unwrap();
        let new = root.path().join("id.cunilab.solmarin");
        let kivori = root.path().join(EARLIER_IDENTIFIERS[0]);
        let immer = root.path().join(EARLIER_IDENTIFIERS[1]);
        (root, new, kivori, immer)
    }

    #[test]
    fn copilot_accounts_come_over_with_their_alerts_switch() {
        use crate::ai::model::Provider;
        use crate::ai::store::AccountStore;

        let (root, new, old, _) = folders();
        let home = root.path().join("home");
        fs::create_dir_all(home.join("second")).unwrap();
        let mut store = AccountStore::open(Some(&old), &home);
        let first = store.add(Provider::Copilot, "Copilot", None).unwrap();
        store
            .add(Provider::Copilot, "Second", home.join("second").to_str())
            .unwrap();
        store.set_alerts(&first.id, true).unwrap();

        assert_eq!(adopt_earlier_config(&new), Adoption::Done);
        let carried = AccountStore::open(Some(&new), &home);
        assert_eq!(carried.accounts(), store.accounts());
        assert!(carried.accounts()[0].alerts_enabled);
    }

    #[test]
    fn every_setting_comes_over_once_and_the_old_folder_stays_as_it_was() {
        let (_root, new, old, _) = folders();
        put(&old, "config.json", SAVED);
        put(&old, "usage-display.json", br#"{"version":1}"#);
        put(
            &old,
            "device-selection.json",
            br#"{"version":1,"product":"buoy"}"#,
        );
        put(&old, "ai-accounts.json", b"accounts");
        put(&old, "ai-endpoint.json", b"of the old run");
        put(
            &old,
            "EBWebView/Default/Local Storage/leveldb/000003.log",
            b"theme",
        );
        put(&old, "EBWebView/Default/Cache/data_0", b"cache");
        let before = snapshot(&old);

        assert_eq!(adopt_earlier_config(&new), Adoption::Done);
        for name in [
            "usage-display.json",
            "device-selection.json",
            "ai-accounts.json",
            "EBWebView/Default/Local Storage/leveldb/000003.log",
        ] {
            assert_eq!(
                fs::read(new.join(name)).unwrap(),
                fs::read(old.join(name)).unwrap()
            );
        }
        assert!(!new.join("ai-endpoint.json").exists());
        assert!(!new.join("EBWebView/Default/Cache").exists());
        assert_eq!(snapshot(&old), before);

        let store = ConfigStore::open(&new);
        assert!(store.notice().is_none(), "{:?}", store.notice());
        assert!(store.file().onboarding.completed);
        assert!(!store.file().asa.reactions);
        assert_eq!(store.file().display.default_view, View::Asa);
        assert_eq!(store.remembered_product().unwrap().id, "bobber");

        // A second start changes nothing, even after a file was removed in the new folder.
        fs::remove_file(new.join("device-selection.json")).unwrap();
        let after = snapshot(&new);
        assert_eq!(adopt_earlier_config(&new), Adoption::Nothing);
        assert_eq!(snapshot(&new), after);
    }

    #[test]
    fn a_folder_from_before_either_rename_is_found_and_the_newer_one_wins() {
        let (_root, new, kivori, immer) = folders();
        put(&immer, "config.json", b"oldest");
        assert_eq!(adopt_earlier_config(&new), Adoption::Done);
        assert_eq!(fs::read(new.join("config.json")).unwrap(), b"oldest");

        fs::remove_dir_all(&new).unwrap();
        put(&kivori, "config.json", b"newer");
        assert_eq!(adopt_earlier_config(&new), Adoption::Done);
        assert_eq!(fs::read(new.join("config.json")).unwrap(), b"newer");
    }

    #[test]
    fn settings_already_in_the_new_folder_are_never_replaced() {
        let (_root, new, old, _) = folders();
        put(&old, "config.json", SAVED);
        put(&old, "ai-accounts.json", b"old");
        put(&new, "config.json", b"new");
        assert_eq!(adopt_earlier_config(&new), Adoption::Nothing);
        assert_eq!(fs::read(new.join("config.json")).unwrap(), b"new");
        assert!(!new.join("ai-accounts.json").exists());
    }

    #[test]
    fn a_broken_old_file_is_recovered_like_any_other_and_the_rest_still_comes_over() {
        let (_root, new, old, _) = folders();
        put(&old, "config.json", b"{ not json");
        put(&old, "ai-accounts.json", b"accounts");
        assert_eq!(adopt_earlier_config(&new), Adoption::Done);
        assert_eq!(fs::read(new.join("ai-accounts.json")).unwrap(), b"accounts");
        assert!(ConfigStore::open(&new).notice().is_some());
        assert_eq!(fs::read(old.join("config.json")).unwrap(), b"{ not json");
    }

    /// Every file a person's choices are in, and a little of the rest.
    const EARLIER_FILES: [&str; 7] = [
        "config.json",
        "usage-display.json",
        "device-selection.json",
        "ai-accounts.json",
        "ai-accounts-extra.json",
        "config.corrupt.json",
        "EBWebView/Default/Local Storage/leveldb/000003.log",
    ];

    /// Held open the way a scanner or a leftover process holds a file: nobody else can read it.
    #[cfg(windows)]
    fn locked(path: &Path) -> fs::File {
        use std::os::windows::fs::OpenOptionsExt;
        fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(path)
            .unwrap()
    }

    #[cfg(windows)]
    #[test]
    fn one_locked_file_never_holds_back_the_others_and_the_next_start_gets_it() {
        for held in EARLIER_FILES {
            let (_root, new, old, _) = folders();
            for name in EARLIER_FILES {
                put(&old, name, name.as_bytes());
            }
            let lock = locked(&old.join(held));
            adopt_earlier_config(&new);
            for name in &EARLIER_FILES[..5] {
                let came = fs::read(new.join(name)).ok();
                let expected = (*name != held).then(|| name.as_bytes().to_vec());
                assert_eq!(came, expected, "{name} with {held} locked");
            }
            drop(lock);
            adopt_earlier_config(&new);
            for name in &EARLIER_FILES[..5] {
                assert_eq!(
                    fs::read(new.join(name)).ok().as_deref(),
                    Some(name.as_bytes()),
                    "{name} after {held} was locked"
                );
            }
        }
    }

    /// A step that cannot read `held`, as when something else has it open.
    fn unreadable(held: &[PathBuf]) -> impl FnMut(&Path) -> io::Result<()> + '_ {
        move |path| {
            if held.iter().any(|file| file == path) {
                return Err(io::ErrorKind::PermissionDenied.into());
            }
            Ok(())
        }
    }

    #[test]
    fn one_unreadable_file_never_holds_back_the_others_on_any_system() {
        for held in EARLIER_FILES {
            let (_root, new, old, _) = folders();
            for name in EARLIER_FILES {
                put(&old, name, name.as_bytes());
            }
            adopt(&new, false, &mut unreadable(&[old.join(held)]));
            for name in &EARLIER_FILES[..5] {
                let came = fs::read(new.join(name)).ok();
                let expected = (*name != held).then(|| name.as_bytes().to_vec());
                assert_eq!(came, expected, "{name} with {held} unreadable");
            }
            adopt_earlier_config(&new);
            for name in &EARLIER_FILES[..5] {
                assert_eq!(
                    fs::read(new.join(name)).ok().as_deref(),
                    Some(name.as_bytes()),
                    "{name} after {held} was unreadable"
                );
            }
        }
    }

    /// The earlier settings, and what this app made while some of them had not come over: the setup
    /// was finished, an account added and a device remembered.
    const EARLIER: [(&str, &[u8]); 4] = [
        ("config.json", SAVED),
        ("usage-display.json", br#"{"version":1}"#),
        (
            "device-selection.json",
            br#"{"version":1,"product":"buoy"}"#,
        ),
        ("ai-accounts.json", br#"{"accounts":["work","home"]}"#),
    ];
    const OWN: [(&str, &[u8]); 4] = [
        (
            "config.json",
            br#"{"version":3,"onboarding":{"completed":true}}"#,
        ),
        (
            "device-selection.json",
            br#"{"version":1,"product":"capstan"}"#,
        ),
        ("ai-accounts.json", br#"{"accounts":["new"]}"#),
        ("ai-accounts-extra.json", br#"{"accounts":["extra"]}"#),
    ];
    /// The files of [`OWN`] that a bad start could not bring over.
    const HELD: [&str; 3] = ["config.json", "device-selection.json", "ai-accounts.json"];

    /// A bad first start, then a run in which this app wrote settings of its own.
    fn after_a_bad_start() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let (root, new, old, _) = folders();
        for (name, bytes) in EARLIER {
            put(&old, name, bytes);
        }
        let held: Vec<_> = HELD.iter().map(|name| old.join(name)).collect();
        assert!(matches!(
            adopt(&new, false, &mut unreadable(&held)),
            Adoption::Incomplete(Unfinished { marked: true, .. })
        ));
        for (name, bytes) in OWN {
            put(&new, name, bytes);
        }
        (root, new, old)
    }

    fn assert_own(new: &Path) {
        for (name, bytes) in OWN {
            assert_eq!(fs::read(new.join(name)).unwrap(), bytes, "{name}");
        }
    }

    fn of(files: &[(&str, &'static [u8])], name: &str) -> Option<&'static [u8]> {
        files
            .iter()
            .find(|(file, _)| *file == name)
            .map(|(_, bytes)| *bytes)
    }

    /// The earlier settings are in place, a copy is kept of each file they replaced, and a file the
    /// earlier app did not have stays as it is.
    fn assert_switched(new: &Path) {
        for name in SETTINGS_FILES {
            let (earlier, own) = (of(&EARLIER, name), of(&OWN, name));
            assert_eq!(
                fs::read(new.join(name)).ok().as_deref(),
                earlier.or(own),
                "{name}"
            );
            if let (Some(_), Some(own)) = (earlier, own) {
                assert_eq!(fs::read(new.join(KEPT).join(name)).unwrap(), own, "{name}");
            }
        }
    }

    /// All this app's settings or all the earlier ones, never some of each.
    fn assert_unmixed(new: &Path, when: &str) -> bool {
        let now = |name: &str| fs::read(new.join(name)).ok();
        let own = OWN
            .iter()
            .all(|(name, bytes)| now(name).as_deref() == Some(*bytes));
        let switched = SETTINGS_FILES
            .iter()
            .all(|name| now(name).as_deref() == of(&EARLIER, name).or(of(&OWN, name)));
        let state: Vec<_> = SETTINGS_FILES
            .iter()
            .map(|name| {
                (
                    name,
                    now(name).map(|bytes| String::from_utf8_lossy(&bytes).len()),
                )
            })
            .collect();
        assert!(own || switched, "mixed {when}: {state:?}");
        switched
    }

    #[test]
    fn a_file_the_earlier_app_never_had_stays_as_it_is() {
        // Kivori 0.3.1 wrote only config.json.
        let (_root, new, old, _) = folders();
        put(&old, "config.json", SAVED);
        adopt(&new, false, &mut unreadable(&[old.join("config.json")]));
        for (name, bytes) in OWN {
            put(&new, name, bytes);
        }
        assert_eq!(adopt_earlier_config(&new), Adoption::Ask);
        use_earlier_settings(&new).unwrap();
        assert_eq!(adopt_earlier_config(&new), Adoption::Switched);
        assert_eq!(fs::read(new.join("config.json")).unwrap(), SAVED);
        for (name, bytes) in &OWN[1..] {
            assert_eq!(fs::read(new.join(name)).unwrap(), *bytes, "{name}");
        }
    }

    #[test]
    fn a_change_made_after_the_swap_stays_when_the_final_note_failed() {
        let (_root, new, _old) = after_a_bad_start();
        use_earlier_settings(&new).unwrap();
        let note = temporary(&new.join(ADOPTED_MARKER));
        assert_eq!(
            adopt(&new, false, &mut unreadable(&[note])),
            Adoption::Switched
        );
        assert!(!new.join(ADOPTED_MARKER).exists());
        put(&new, "config.json", b"changed afterwards");
        assert_eq!(adopt_earlier_config(&new), Adoption::Done);
        assert_eq!(
            fs::read(new.join("config.json")).unwrap(),
            b"changed afterwards"
        );
    }

    /// Every step of a swap that goes through: what is read, written, renamed and removed.
    fn swap_steps() -> Vec<PathBuf> {
        let (_root, new, _old) = after_a_bad_start();
        use_earlier_settings(&new).unwrap();
        let mut steps = Vec::new();
        adopt(&new, false, &mut |path| {
            steps.push(
                path.strip_prefix(new.parent().unwrap())
                    .unwrap()
                    .to_path_buf(),
            );
            Ok(())
        });
        steps
    }

    #[test]
    fn a_swap_is_all_or_nothing_whichever_step_keeps_failing() {
        for (broken, path) in swap_steps().into_iter().enumerate() {
            let (_root, new, _old) = after_a_bad_start();
            use_earlier_settings(&new).unwrap();
            let held = new.parent().unwrap().join(&path);
            let mut seen = 0;
            // From this step on, everything asked of that one file is refused.
            let result = adopt(&new, false, &mut |asked| {
                seen += 1;
                if seen > broken && asked == held {
                    return Err(io::ErrorKind::PermissionDenied.into());
                }
                Ok(())
            });
            let when = format!("with step {broken} ({}) failing", path.display());
            let switched = assert_unmixed(&new, &when);
            assert!(
                switched || result == Adoption::Switching,
                "{when}: {result:?}"
            );
            // Whatever failed, the next start finishes what the person chose.
            adopt_earlier_config(&new);
            assert_switched(&new);
        }
    }

    /// A swap cut off after `cut` steps.
    fn cut_off(new: &Path, cut: usize) {
        let mut seen = 0;
        let stopped = catch_unwind(AssertUnwindSafe(|| {
            adopt(new, false, &mut |_| {
                assert!(seen != cut, "the process ends here");
                seen += 1;
                Ok(())
            })
        }));
        assert!(stopped.is_err(), "step {cut}");
    }

    #[test]
    fn after_a_cut_a_swap_that_cannot_go_on_is_put_back() {
        for cut in 0..swap_steps().len() {
            let (_root, new, old) = after_a_bad_start();
            use_earlier_settings(&new).unwrap();
            cut_off(&new, cut);
            adopt(
                &new,
                false,
                &mut unreadable(&[old.join("ai-accounts.json")]),
            );
            assert_unmixed(&new, &format!("after step {cut}"));
        }
    }

    #[test]
    fn dont_try_again_after_a_cut_never_keeps_a_mix() {
        for cut in 0..swap_steps().len() {
            let (_root, new, _old) = after_a_bad_start();
            use_earlier_settings(&new).unwrap();
            cut_off(&new, cut);
            keep_own_settings(&new).unwrap();
            assert!(new.join(KEEP_OWN_MARKER).exists());
            assert_eq!(adopt_earlier_config(&new), Adoption::Nothing);
            assert_unmixed(&new, &format!("after step {cut}"));
        }
    }

    /// A swap whose third file cannot be put in place, and whose first cannot be put back either.
    fn left_half_way() -> (tempfile::TempDir, PathBuf) {
        let (root, new, _old) = after_a_bad_start();
        use_earlier_settings(&new).unwrap();
        let (first, third) = (new.join("config.json"), new.join("ai-accounts.json"));
        let mut replaced = false;
        let result = adopt(&new, false, &mut |path| {
            // The third file refuses to be replaced; reading it still works.
            let refused = (path == third && staged(&third).exists())
                || (replaced && path == temporary(&first));
            if path == first && fs::read(&first).is_ok_and(|bytes| bytes == SAVED) {
                replaced = true;
            }
            if refused {
                return Err(io::ErrorKind::PermissionDenied.into());
            }
            Ok(())
        });
        assert_eq!(result, Adoption::Switching);
        assert_eq!(
            fs::read(&first).unwrap(),
            SAVED,
            "the first file stayed swapped"
        );
        assert_eq!(fs::read(&third).unwrap(), OWN[2].1);
        (root, new)
    }

    fn keep_own_after_a_half_swap() -> (tempfile::TempDir, PathBuf) {
        let (root, new) = left_half_way();
        keep_own_settings(&new).unwrap();
        // The running app saved after the click, before it could exit.
        put(&new, CONFIG_FILE, b"saved before exit");
        (root, new)
    }

    fn keep_own_steps() -> Vec<PathBuf> {
        let (_root, new) = keep_own_after_a_half_swap();
        let mut steps = Vec::new();
        assert_eq!(
            adopt(&new, false, &mut |path| {
                steps.push(path.strip_prefix(&new).unwrap().to_path_buf());
                Ok(())
            }),
            Adoption::Nothing
        );
        steps
    }

    fn assert_kept_after_restart(new: &Path) {
        assert_eq!(adopt_earlier_config(new), Adoption::Nothing);
        assert_eq!(fs::read(new.join(CONFIG_FILE)).unwrap(), OWN[0].1);
        assert_eq!(
            fs::read(kept_folder(new).join("config-2.json")).unwrap(),
            b"saved before exit"
        );
        for note in [KEEP_OWN_MARKER, CHOSEN_MARKER, PENDING_MARKER] {
            assert!(!new.join(note).exists(), "{note} was left behind");
        }
    }

    #[test]
    fn each_keep_own_put_back_step_can_fail_and_stays_for_the_next_start() {
        for (broken, path) in keep_own_steps().into_iter().enumerate() {
            let (_root, new) = keep_own_after_a_half_swap();
            let copies = snapshot(&kept_folder(&new));
            let held = new.join(path);
            let mut seen = 0;
            let result = adopt(&new, false, &mut |asked| {
                seen += 1;
                if seen > broken && asked == held {
                    return Err(io::ErrorKind::PermissionDenied.into());
                }
                Ok(())
            });
            assert_eq!(result, Adoption::Switching, "step {broken}: {held:?}");
            assert!(new.join(KEEP_OWN_MARKER).exists());
            for copy in copies {
                assert!(snapshot(&kept_folder(&new)).contains(&copy));
            }
            assert_kept_after_restart(&new);
        }
    }

    #[test]
    fn a_cut_at_each_keep_own_step_resumes_and_keeps_the_last_save() {
        for cut in 0..keep_own_steps().len() {
            let (_root, new) = keep_own_after_a_half_swap();
            cut_off(&new, cut);
            assert_kept_after_restart(&new);
        }
    }

    #[test]
    fn keep_own_success_cleans_up_and_saves_settings_written_before_exit() {
        let (_root, new) = keep_own_after_a_half_swap();
        assert_kept_after_restart(&new);
        assert_eq!(adopt_earlier_config(&new), Adoption::Nothing);
    }

    #[test]
    fn a_file_the_person_did_not_have_is_removed_during_keep_own() {
        let (_root, new) = left_half_way();
        let journal = new.join(CHOSEN_MARKER);
        let mut changes = fs::read_to_string(&journal).unwrap();
        changes.push_str("\ndevice-selection.json\t");
        fs::write(journal, changes).unwrap();
        put(&new, "device-selection.json", b"earlier selection");
        keep_own_settings(&new).unwrap();
        let target = new.join("device-selection.json");
        let mut read = false;
        assert_eq!(
            adopt(&new, false, &mut |path| {
                if path == target && std::mem::replace(&mut read, true) {
                    return Err(io::ErrorKind::PermissionDenied.into());
                }
                Ok(())
            }),
            Adoption::Switching
        );
        assert!(target.exists());
        assert!(new.join(KEEP_OWN_MARKER).exists());
        assert_eq!(adopt_earlier_config(&new), Adoption::Nothing);
        assert!(!target.exists());
    }

    #[test]
    fn a_cut_while_keeping_the_current_settings_leaves_the_card_or_ends_it() {
        for noted in [false, true] {
            let mut cuts = 0;
            loop {
                let (_root, new) = left_half_way();
                fs::remove_file(new.join("before-Kivori/config.json")).unwrap();
                if noted {
                    keep_own_settings(&new).unwrap();
                }
                let live = fs::read(new.join("config.json")).unwrap();
                let mut steps = 0;
                let cut = catch_unwind(AssertUnwindSafe(|| {
                    keep_as_they_are(&new, &mut |_| {
                        assert!(steps != cuts, "cut");
                        steps += 1;
                        Ok(())
                    })
                }));
                let ended = new.join(ADOPTED_MARKER).exists();
                let next = adopt_earlier_config(&new);
                let expected = if ended {
                    Adoption::Nothing
                } else {
                    Adoption::Switching
                };
                assert_eq!(next, expected, "cut {cuts}, noted {noted}");
                assert_eq!(fs::read(new.join("config.json")).unwrap(), live);
                if cut.is_ok() {
                    assert!(ended);
                    fs::remove_file(new.join("config.json")).unwrap();
                    assert!(missing_settings(&new).is_empty(), "nothing more to say");
                    break;
                }
                cuts += 1;
            }
            assert!(cuts >= 2, "both the write and the rename were cut");
        }
    }

    #[test]
    fn a_missing_named_copy_stops_keep_own_until_the_copy_returns() {
        let (_root, new) = left_half_way();
        keep_own_settings(&new).unwrap();
        let copy = kept_folder(&new).join(CONFIG_FILE);
        let own = fs::read(&copy).unwrap();
        fs::remove_file(&copy).unwrap();
        let before = snapshot(&new);
        assert_eq!(adopt_earlier_config(&new), Adoption::Switching);
        assert_eq!(snapshot(&new), before);

        fs::write(copy, own).unwrap();
        assert_eq!(adopt_earlier_config(&new), Adoption::Nothing);
        assert_eq!(fs::read(new.join(CONFIG_FILE)).unwrap(), OWN[0].1);
        assert!(!new.join(KEEP_OWN_MARKER).exists());
    }

    #[test]
    fn a_missing_copy_is_named_over_several_starts_and_nothing_is_touched() {
        let (_root, new) = left_half_way();
        keep_own_settings(&new).unwrap();
        let copy = kept_folder(&new).join(CONFIG_FILE);
        let own = fs::read(&copy).unwrap();
        fs::remove_file(&copy).unwrap();
        let before = snapshot(&new);
        for _ in 0..3 {
            assert_eq!(adopt_earlier_config(&new), Adoption::Switching);
            assert_eq!(missing_copies(&new).unwrap(), std::slice::from_ref(&copy));
            assert_eq!(snapshot(&new), before);
        }
        fs::write(&copy, own).unwrap();
        assert!(missing_copies(&new).unwrap().is_empty());
        assert_eq!(adopt_earlier_config(&new), Adoption::Nothing);
        assert_eq!(fs::read(new.join(CONFIG_FILE)).unwrap(), OWN[0].1);
    }

    #[test]
    fn no_copy_is_missed_once_the_settings_are_back() {
        let (_root, new) = left_half_way();
        keep_own_settings(&new).unwrap();
        // Cut off after the final marker: the cleaning that is left needs no copy.
        put(&new, CONFIG_FILE, OWN[0].1);
        put(&new, ADOPTED_MARKER, b"kept");
        fs::remove_dir_all(kept_folder(&new)).unwrap();
        assert!(missing_copies(&new).unwrap().is_empty());
        assert_eq!(adopt_earlier_config(&new), Adoption::Nothing);
    }

    #[test]
    fn settings_that_are_gone_are_named_but_not_ones_that_never_were() {
        let (_root, new) = left_half_way();
        assert!(missing_settings(&new).is_empty());
        fs::remove_file(new.join(CONFIG_FILE)).unwrap();
        fs::remove_file(new.join("ai-accounts.json")).unwrap();
        // Not part of the swap: this app may never have written it.
        fs::remove_file(new.join("ai-accounts-extra.json")).unwrap();
        assert_eq!(
            missing_settings(&new),
            [new.join(CONFIG_FILE), new.join("ai-accounts.json")]
        );
    }

    #[test]
    fn settings_put_back_by_a_swap_that_then_fails_are_no_longer_said_to_be_gone() {
        let (_root, new) = left_half_way();
        let live = new.join(CONFIG_FILE);
        fs::remove_file(&live).unwrap();
        assert_eq!(missing_settings(&new), std::slice::from_ref(&live));
        // The copy puts it back; the earlier settings then cannot be staged again.
        let waiting = staged(&live);
        let result = adopt(&new, false, &mut |path| {
            if path == waiting {
                return Err(io::ErrorKind::PermissionDenied.into());
            }
            Ok(())
        });
        assert_eq!(result, Adoption::Switching);
        assert_eq!(fs::read(&live).unwrap(), OWN[0].1);
        assert!(missing_settings(&new).is_empty());
    }

    #[test]
    fn the_next_start_cleans_up_a_cut_after_the_final_keep_own_marker() {
        let (_root, new) = left_half_way();
        keep_own_settings(&new).unwrap();
        // The final marker has landed. Cleanup may have gone no further.
        put(&new, CONFIG_FILE, OWN[0].1);
        put(&new, ADOPTED_MARKER, b"kept");
        assert_eq!(adopt_earlier_config(&new), Adoption::Nothing);
        for note in [KEEP_OWN_MARKER, CHOSEN_MARKER, PENDING_MARKER] {
            assert!(!new.join(note).exists(), "{note} was left behind");
        }
        assert_eq!(fs::read(new.join(CONFIG_FILE)).unwrap(), OWN[0].1);
    }

    #[test]
    fn dont_try_again_puts_a_half_swap_back_first() {
        let (_root, new) = left_half_way();
        // A cut in the keep marker must leave the card and marker in place.
        let held = [temporary(&new.join(KEEP_OWN_MARKER))];
        assert!(keep_own(&new, &mut unreadable(&held)).is_err());
        assert!(!new.join(ADOPTED_MARKER).exists());

        // Marker success defers every restore until the next start.
        put(&new, "ai-accounts.json", b"changed meanwhile");
        keep_own_settings(&new).unwrap();
        assert_eq!(adopt_earlier_config(&new), Adoption::Nothing);
        assert_eq!(fs::read(new.join("config.json")).unwrap(), OWN[0].1);
        assert_eq!(
            fs::read(new.join("ai-accounts.json")).unwrap(),
            b"changed meanwhile",
            "a file that was never swapped is left alone"
        );
        assert_eq!(adopt_earlier_config(&new), Adoption::Nothing);
    }

    #[test]
    fn a_half_swap_is_finished_by_the_next_start_and_what_changed_is_kept() {
        let (_root, new) = left_half_way();
        put(&new, "config.json", b"changed meanwhile");
        assert_eq!(adopt_earlier_config(&new), Adoption::Switched);
        assert_switched(&new);
        assert_eq!(
            fs::read(new.join(KEPT).join("config-2.json")).unwrap(),
            b"changed meanwhile"
        );
    }

    #[test]
    fn the_note_of_the_first_start_is_read_again_while_it_is_held() {
        let (_root, new, _old) = after_a_bad_start();
        use_earlier_settings(&new).unwrap();
        let note = new.join(PENDING_MARKER);
        let mut refusals = 2;
        let result = adopt(&new, false, &mut |path| {
            if path == note && refusals > 0 {
                refusals -= 1;
                return Err(io::ErrorKind::PermissionDenied.into());
            }
            Ok(())
        });
        assert_eq!(result, Adoption::Switched);
        assert_switched(&new);
    }

    #[test]
    fn an_answer_that_cannot_be_read_about_counts_as_failed() {
        let (_root, new, _old) = after_a_bad_start();
        use_earlier_settings(&new).unwrap();
        let note = [new.join(PENDING_MARKER)];
        assert_eq!(
            adopt(&new, false, &mut unreadable(&note)),
            Adoption::Switching
        );
        assert_own(&new);
    }

    #[test]
    fn after_a_bad_start_the_person_is_asked_until_they_answer() {
        let (_root, new, old) = after_a_bad_start();
        let earlier = snapshot(&old);
        // Closing the card records nothing, so every start asks the same and changes nothing.
        for _ in 0..3 {
            assert_eq!(adopt_earlier_config(&new), Adoption::Ask);
            assert_own(&new);
        }
        // What had no conflict came over.
        assert!(new.join("usage-display.json").exists());
        assert!(!new.join(KEPT).exists());
        assert_eq!(snapshot(&old), earlier);
    }

    #[test]
    fn keeping_the_new_settings_ends_it_for_good() {
        let (_root, new, _old) = after_a_bad_start();
        assert_eq!(adopt_earlier_config(&new), Adoption::Ask);
        keep_own_settings(&new).unwrap();
        for _ in 0..2 {
            assert_eq!(adopt_earlier_config(&new), Adoption::Nothing);
            assert_own(&new);
        }
        assert!(!new.join(PENDING_MARKER).exists());
    }

    #[test]
    fn using_the_earlier_settings_puts_them_in_place_and_keeps_a_copy() {
        let (_root, new, old) = after_a_bad_start();
        assert_eq!(adopt_earlier_config(&new), Adoption::Ask);
        let earlier = snapshot(&old);
        use_earlier_settings(&new).unwrap();
        // Nothing moves before the next start: the running app holds the settings.
        assert_own(&new);
        assert_eq!(adopt_earlier_config(&new), Adoption::Switched);
        assert_switched(&new);
        assert_eq!(snapshot(&old), earlier);
        assert!(!new.join(CHOSEN_MARKER).exists());

        put(&new, "config.json", b"changed later");
        assert_eq!(adopt_earlier_config(&new), Adoption::Nothing);
    }

    #[test]
    fn while_an_earlier_file_is_locked_nobody_is_asked_and_nothing_changes() {
        let (_root, new, old) = after_a_bad_start();
        for held in ["config.json", "usage-display.json"] {
            let held = [old.join(held)];
            assert!(
                matches!(
                    adopt(&new, false, &mut unreadable(&held)),
                    Adoption::Incomplete(_)
                ),
                "{held:?}"
            );
            assert_own(&new);
        }
        assert_eq!(adopt_earlier_config(&new), Adoption::Ask);

        // Locked again between the answer and the start that carries it out.
        use_earlier_settings(&new).unwrap();
        let held = [old.join("ai-accounts.json")];
        assert_eq!(
            adopt(&new, false, &mut unreadable(&held)),
            Adoption::Switching
        );
        assert_own(&new);
        assert_eq!(adopt_earlier_config(&new), Adoption::Switched);
        assert_switched(&new);
    }

    #[test]
    fn a_change_cut_off_anywhere_loses_nothing_and_is_finished() {
        let mut steps = 0;
        let (_root, new, _old) = after_a_bad_start();
        use_earlier_settings(&new).unwrap();
        adopt(&new, false, &mut |_| {
            steps += 1;
            Ok(())
        });
        assert!(steps > 3 * OWN.len(), "{steps} steps");

        for cut in 0..steps {
            let (_root, new, _old) = after_a_bad_start();
            use_earlier_settings(&new).unwrap();
            let mut seen = 0;
            let stopped = catch_unwind(AssertUnwindSafe(|| {
                adopt(&new, false, &mut |_| {
                    assert!(seen != cut, "the process ends here");
                    seen += 1;
                    Ok(())
                })
            }));
            assert!(stopped.is_err(), "step {cut}");
            for (name, bytes) in OWN {
                let there = fs::read(new.join(name)).ok();
                let kept = fs::read(new.join(KEPT).join(name)).ok();
                assert!(
                    there.as_deref() == Some(bytes) || kept.as_deref() == Some(bytes),
                    "{name} is gone after step {cut}"
                );
            }
            assert!(
                matches!(
                    adopt_earlier_config(&new),
                    Adoption::Switched | Adoption::Done | Adoption::Nothing
                ),
                "step {cut}"
            );
            assert_switched(&new);
        }
    }

    #[test]
    fn a_change_made_while_the_switch_is_pending_is_kept_too() {
        let (_root, new, _old) = after_a_bad_start();
        use_earlier_settings(&new).unwrap();
        // config.json is switched, then the accounts file cannot be written.
        let blocked = new.join("ai-accounts.json");
        let mut refused = |path: &Path| {
            if path == staged(&blocked) {
                return Err(io::ErrorKind::PermissionDenied.into());
            }
            Ok(())
        };
        assert_eq!(adopt(&new, false, &mut refused), Adoption::Switching);
        put(&new, "config.json", b"changed meanwhile");
        assert_eq!(adopt_earlier_config(&new), Adoption::Switched);
        assert_eq!(
            fs::read(new.join(KEPT).join("config.json")).unwrap(),
            OWN[0].1
        );
        assert_eq!(
            fs::read(new.join(KEPT).join("config-2.json")).unwrap(),
            b"changed meanwhile"
        );
    }

    #[test]
    fn settings_that_say_the_same_are_not_asked_about() {
        let (_root, new, old, _) = folders();
        put(&old, "config.json", SAVED);
        put(
            &old,
            "device-selection.json",
            br#"{"version":1,"product":"buoy"}"#,
        );
        let held = [old.join("config.json"), old.join("device-selection.json")];
        adopt(&new, false, &mut unreadable(&held));
        // The same things in today's words and another order.
        put(
            &new,
            "config.json",
            br#"{"display":{"secondaryView":"clock","defaultView":"asa"},
            "asa":{"intensity":"high","reactions":false},
            "onboarding":{"completed":true},"version":3}"#,
        );
        put(
            &new,
            "device-selection.json",
            br#"{"product":"bobber","version":1}"#,
        );
        assert_eq!(adopt_earlier_config(&new), Adoption::Done);
        assert!(!new.join(KEPT).exists());
    }

    #[test]
    fn a_rename_refused_for_a_moment_is_asked_again() {
        let (_root, new, old, _) = folders();
        put(&old, "config.json", b"config");
        let mut refusals = std::collections::HashMap::new();
        let mut scanner = |path: &Path| {
            // The mark, the file and the finished note are each held twice.
            if path.parent() == Some(new.as_path()) && temporary(path).exists() {
                let seen: &mut u32 = refusals.entry(path.to_path_buf()).or_default();
                *seen += 1;
                if *seen <= 2 {
                    return Err(io::ErrorKind::PermissionDenied.into());
                }
            }
            Ok(())
        };
        assert_eq!(adopt(&new, false, &mut scanner), Adoption::Done);
        assert_eq!(refusals.len(), 3);
        assert_eq!(fs::read(new.join("config.json")).unwrap(), b"config");
    }

    #[test]
    fn a_mark_that_could_not_be_written_is_written_when_the_notice_closes() {
        let (_root, new, old, _) = folders();
        put(&old, "config.json", SAVED);
        put(&old, "ai-accounts.json", b"accounts");
        let mark = temporary(&new.join(PENDING_MARKER));
        let mut full = |path: &Path| {
            if path == mark {
                return Err(io::ErrorKind::StorageFull.into());
            }
            Ok(())
        };
        let Adoption::Incomplete(unfinished) = adopt(&new, false, &mut full) else {
            panic!("nothing was noted");
        };
        assert!(!unfinished.marked);
        assert!(!new.join("config.json").exists());

        // There is room again when the person closes the notice; then they finish the setup.
        assert!(note_unfinished(&new, &unfinished));
        put(&new, "config.json", OWN[0].1);
        assert_eq!(adopt_earlier_config(&new), Adoption::Ask);
        assert_eq!(fs::read(new.join("ai-accounts.json")).unwrap(), b"accounts");
    }

    #[test]
    fn a_start_that_is_cut_off_anywhere_leaves_whole_files_and_the_next_one_finishes() {
        let all = |old: &Path| {
            for name in EARLIER_FILES {
                put(old, name, name.as_bytes());
            }
        };
        let mut steps = 0;
        let (_root, new, old, _) = folders();
        all(&old);
        adopt(&new, false, &mut |_| {
            steps += 1;
            Ok(())
        });
        assert!(steps > 2 * EARLIER_FILES.len(), "{steps} steps");

        for cut in 0..steps {
            let (_root, new, old, _) = folders();
            all(&old);
            let mut seen = 0;
            let stopped = catch_unwind(AssertUnwindSafe(|| {
                adopt(&new, false, &mut |_| {
                    assert!(seen != cut, "the process ends here");
                    seen += 1;
                    Ok(())
                })
            }));
            assert!(stopped.is_err(), "step {cut}");
            for name in EARLIER_FILES {
                if let Ok(bytes) = fs::read(new.join(name)) {
                    assert_eq!(bytes, name.as_bytes(), "half a file after step {cut}");
                }
            }
            assert!(matches!(
                adopt_earlier_config(&new),
                Adoption::Done | Adoption::Nothing
            ));
            for name in EARLIER_FILES {
                assert_eq!(
                    fs::read(new.join(name)).ok().as_deref(),
                    Some(name.as_bytes()),
                    "{name} after step {cut}"
                );
            }
            assert!(new.join(ADOPTED_MARKER).exists(), "step {cut}");
        }
    }

    #[test]
    fn a_file_that_stays_unreadable_is_asked_for_again_at_every_start() {
        let (_root, new, old, immer) = folders();
        put(&old, "config.json", b"newer");
        put(&old, "ai-accounts.json", b"accounts");
        put(&immer, "config.json", b"oldest");
        let mut refused = |path: &Path| {
            if path == old.join("config.json") {
                return Err(io::ErrorKind::PermissionDenied.into());
            }
            Ok(())
        };
        for _ in 0..2 {
            assert!(matches!(
                adopt(&new, false, &mut refused),
                Adoption::Incomplete(_)
            ));
            // The older folder does not stand in for the newer one.
            assert!(!new.join("config.json").exists());
            assert_eq!(fs::read(new.join("ai-accounts.json")).unwrap(), b"accounts");
        }
        assert_eq!(adopt_earlier_config(&new), Adoption::Done);
        assert_eq!(fs::read(new.join("config.json")).unwrap(), b"newer");
        assert!(!new.join(PENDING_MARKER).exists());
    }

    #[test]
    fn on_macos_the_webview_storage_comes_from_the_library_and_the_permission_is_asked_again() {
        let root = tempfile::tempdir().unwrap();
        let support = root.path().join("Library/Application Support");
        let webkit = root.path().join("Library/WebKit");
        let new = support.join("id.cunilab.solmarin");
        let saved = br#"{"onboarding":{"completed":true,"accessibilityAsked":true}}"#;
        put(&support.join(EARLIER_IDENTIFIERS[0]), "config.json", saved);
        put(
            &webkit.join(EARLIER_IDENTIFIERS[0]),
            "WebsiteData/LocalStorage/theme",
            b"dark",
        );
        assert_eq!(adopt(&new, true, &mut |_| Ok(())), Adoption::Done);
        assert_eq!(
            fs::read(webkit.join("id.cunilab.solmarin/WebsiteData/LocalStorage/theme")).unwrap(),
            b"dark"
        );
        let config: Value =
            serde_json::from_slice(&fs::read(new.join("config.json")).unwrap()).unwrap();
        assert_eq!(config["onboarding"]["accessibilityAsked"], false);
        assert_eq!(config["onboarding"]["completed"], true);

        // Elsewhere the file comes over as it is.
        fs::remove_dir_all(&new).unwrap();
        assert_eq!(adopt(&new, false, &mut |_| Ok(())), Adoption::Done);
        assert_eq!(fs::read(new.join("config.json")).unwrap(), saved);
    }

    #[test]
    fn webview_storage_that_cannot_be_copied_whole_is_left_out_and_never_mixed() {
        let (_root, new, old, _) = folders();
        let storage = "EBWebView/Default/Local Storage/leveldb";
        put(&old, "config.json", b"config");
        put(&old, &format!("{storage}/000003.log"), b"theme");
        put(&old, &format!("{storage}/LOCK"), b"");
        let mut refused = |path: &Path| {
            if path.ends_with("000003.log") {
                return Err(io::ErrorKind::PermissionDenied.into());
            }
            Ok(())
        };
        assert_eq!(adopt(&new, false, &mut refused), Adoption::Done);
        assert!(!new.join("EBWebView/Default/Local Storage").exists());

        // This app's own storage is left as it is.
        fs::remove_dir_all(&new).unwrap();
        put(&new, &format!("{storage}/000001.log"), b"own");
        assert_eq!(adopt_earlier_config(&new), Adoption::Done);
        assert!(!new.join(format!("{storage}/000003.log")).exists());
        assert!(!new.join(format!("{storage}/LOCK")).exists());
    }

    #[test]
    fn nothing_happens_without_earlier_settings() {
        let (_root, new, old, _) = folders();
        assert_eq!(adopt_earlier_config(&new), Adoption::Nothing);
        fs::create_dir_all(old.join("EBWebView/Default/Cache")).unwrap();
        assert_eq!(adopt_earlier_config(&new), Adoption::Nothing);
        assert!(!new.exists());
    }

    #[test]
    fn the_test_builds_section_is_renamed_with_its_file() {
        let mut raw = serde_json::json!({"version": 4, "buoy": {"a": 1}, "display": {"defaultView": "clock"}});
        renew_config(&mut raw);
        assert_eq!(raw["bobber"]["a"], 1);
        assert!(raw.get("buoy").is_none());
        assert_eq!(raw["display"]["defaultView"], "clock");
    }
}
