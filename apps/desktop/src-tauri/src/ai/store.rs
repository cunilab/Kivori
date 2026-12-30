//! The account list, `ai-accounts.json`. It holds names and folder paths, never a secret.

use std::collections::HashMap;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::hooks::{HookError, UpgradeStatus, UpgradeWrite};
use super::model::{Account, Provider, NAME_MAX};
use super::now_ms;

const FILE: &str = "ai-accounts.json";
const TMP: &str = "ai-accounts.json.tmp";
/// A longer file is set aside as unreadable, so none is written. It holds thousands of removed
/// folders: every one is kept.
const MAX_BYTES: u64 = 1024 * 1024;
const MAX_ACCOUNTS: usize = 12;
const ID_BYTES: usize = 8;

/// Why an account change was refused. [`AccountError::code`] is what the webview translates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccountError {
    InvalidName,
    /// Another account of this tool already uses the folder.
    FolderUsed,
    FolderMissing,
    Unknown,
    DeviceDisconnected,
    /// The list could not be saved, or is full.
    Failed,
}

impl AccountError {
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::InvalidName => "invalidName",
            Self::FolderUsed => "folderUsed",
            Self::FolderMissing => "folderMissing",
            Self::Unknown => "unknownAccount",
            Self::DeviceDisconnected => "deviceDisconnected",
            Self::Failed => "failed",
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct File {
    version: u32,
    accounts: Vec<Account>,
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    hook_upgrades: HashMap<String, UpgradeStatus>,
    /// The first search for sign-ins has run.
    #[serde(default)]
    searched: bool,
    /// The folders of removed accounts. A search does not add them again.
    #[serde(default)]
    removed: Vec<Saved>,
    /// Folders without an account where asking may have cost something. A search does not ask about
    /// them again.
    #[serde(default)]
    costly: Vec<Saved>,
    /// Folders for which the last search got no clear answer about a sign-in.
    #[serde(default)]
    unchecked: Vec<Saved>,
}

/// A folder of one tool, as saved.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Saved {
    provider: Provider,
    /// `None` = the tool's own default folder.
    folder: Option<PathBuf>,
}

/// The accounts and where they are saved.
#[derive(Debug)]
pub struct AccountStore {
    /// `None` = nowhere to save; every change then fails.
    dir: Option<PathBuf>,
    home: PathBuf,
    /// What is saved.
    file: File,
    /// A change that is kept here but could not be saved yet.
    unsaved: bool,
}

/// The folder a tool uses when nothing tells it otherwise.
#[must_use]
pub fn default_folder(provider: Provider, home: &Path) -> PathBuf {
    home.join(match provider {
        Provider::Claude => ".claude",
        Provider::Codex => ".codex",
    })
}

/// The start of the name of a found account.
const fn tool_name(provider: Provider) -> &'static str {
    match provider {
        Provider::Claude => "Claude",
        Provider::Codex => "Codex",
    }
}

/// A form of a folder path that is equal for two spellings of one folder.
pub(crate) fn identity(path: &Path) -> String {
    let real = fs::canonicalize(path).unwrap_or_else(|_| path.components().collect());
    let text = real.to_string_lossy().into_owned();
    if cfg!(windows) {
        text.to_lowercase()
    } else {
        text
    }
}

pub(crate) fn valid_id(id: &str) -> bool {
    id.len() == ID_BYTES * 2 && id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn clean_name(name: &str) -> Result<String, AccountError> {
    let name = name.trim();
    let length = name.chars().count();
    if length == 0 || length > NAME_MAX || name.chars().any(char::is_control) {
        return Err(AccountError::InvalidName);
    }
    Ok(name.to_string())
}

fn new_id() -> Result<String, AccountError> {
    let mut bytes = [0u8; ID_BYTES];
    getrandom::fill(&mut bytes).map_err(|_| AccountError::Failed)?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

impl AccountStore {
    /// Opens the list in `dir`. Never fails: a file that cannot be read is set aside.
    #[must_use]
    pub fn open(dir: Option<&Path>, home: &Path) -> Self {
        let mut store = Self {
            dir: dir.map(Path::to_path_buf),
            home: home.to_path_buf(),
            file: File {
                version: 1,
                ..File::default()
            },
            unsaved: false,
        };
        let Some(dir) = dir else { return store };
        let path = dir.join(FILE);
        let Ok(meta) = fs::metadata(&path) else {
            return store;
        };
        let parsed = (meta.len() <= MAX_BYTES)
            .then(|| fs::read(&path).ok())
            .flatten()
            .and_then(|bytes| serde_json::from_slice::<File>(&bytes).ok())
            .filter(|file| file.version == 1);
        match parsed {
            Some(file) => {
                store.file.searched = file.searched;
                store.file.removed = file.removed;
                store.file.costly = file.costly;
                store.file.unchecked = file.unchecked;
                let mut upgrades = file.hook_upgrades;
                for account in file.accounts.into_iter().take(MAX_ACCOUNTS) {
                    let sound = valid_id(&account.id)
                        && clean_name(&account.name).is_ok()
                        && store.get(&account.id).is_none();
                    if sound {
                        if let Some(status) = upgrades.remove(&account.id) {
                            store.file.hook_upgrades.insert(account.id.clone(), status);
                        }
                        store.file.accounts.push(account);
                    }
                }
            }
            None => {
                let aside = dir.join(format!("ai-accounts.unreadable-{}.json", now_ms()));
                if fs::rename(&path, aside).is_err() {
                    // Keep the file: without a safe copy it must not be replaced.
                    store.dir = None;
                }
            }
        }
        store
    }

    #[must_use]
    pub fn accounts(&self) -> &[Account] {
        &self.file.accounts
    }

    #[must_use]
    pub fn get(&self, id: &str) -> Option<&Account> {
        self.file.accounts.iter().find(|account| account.id == id)
    }

    pub fn hook_upgrade(&self, id: &str) -> Option<&UpgradeStatus> {
        self.file.hook_upgrades.get(id)
    }

    pub fn hook_problems(&self) -> impl Iterator<Item = &HookError> {
        self.file
            .hook_upgrades
            .values()
            .filter_map(UpgradeStatus::problem)
    }

    /// If this cannot be saved, the automatic write must stop before replacing the settings.
    pub fn begin_hook_upgrade(&mut self, id: &str, write: UpgradeWrite) -> Result<(), HookError> {
        let mut next = self.file.clone();
        next.hook_upgrades
            .insert(id.to_string(), UpgradeStatus::Writing(write));
        self.save(next).map_err(|_| HookError::Failed)
    }

    pub fn finish_hook_upgrade(&mut self, id: &str, status: Option<UpgradeStatus>) {
        if let Some(status) = status {
            self.file.hook_upgrades.insert(id.to_string(), status);
        } else if self.file.hook_upgrades.remove(id).is_none() {
            return;
        }
        // The original record is sufficient to recover after a restart if this update fails.
        self.unsaved = true;
        self.retry_save();
    }

    pub fn clear_resolved_hook_recoveries(&mut self) -> bool {
        let before = self.file.hook_upgrades.len();
        self.file.hook_upgrades.retain(|_, status| {
            !matches!(status, UpgradeStatus::Recovery { .. }) || status.problem().is_some()
        });
        let changed = before != self.file.hook_upgrades.len();
        self.unsaved |= changed;
        changed
    }

    pub fn confirm_hook_recovery(&mut self, id: &str) -> Result<(), String> {
        let Some(status @ UpgradeStatus::Recovery { .. }) = self.hook_upgrade(id) else {
            return Ok(());
        };
        if !status.can_confirm_repair() {
            return Err("settingsRecoveryPending".into());
        }
        let mut next = self.file.clone();
        next.hook_upgrades.remove(id);
        self.save(next).map_err(|error| error.code().to_string())
    }

    /// Only used while AI services are active. Opening the account store does not read tool files.
    pub fn resume_hook_upgrades(&mut self) -> bool {
        let mut changed = false;
        for account in &self.file.accounts {
            if let Some(UpgradeStatus::Writing(write)) = self.file.hook_upgrades.get(&account.id) {
                let status = write.inspect(account.provider == Provider::Codex);
                if let Some(status) = status {
                    self.file.hook_upgrades.insert(account.id.clone(), status);
                } else {
                    self.file.hook_upgrades.remove(&account.id);
                }
                changed = true;
            }
        }
        self.unsaved |= changed;
        changed
    }

    /// The folder this account's tool actually uses.
    #[must_use]
    pub fn config_dir(&self, account: &Account) -> PathBuf {
        account
            .folder
            .clone()
            .unwrap_or_else(|| default_folder(account.provider, &self.home))
    }

    /// One folder of one tool, however it is spelled.
    pub(crate) fn folder_identity(&self, provider: Provider, folder: Option<&Path>) -> String {
        match folder {
            Some(folder) => identity(folder),
            None => identity(&default_folder(provider, &self.home)),
        }
    }

    /// Whether `saved` is this tool's folder with the identity `wanted`.
    fn is_same(&self, provider: Provider, saved: &Saved, wanted: &str) -> bool {
        saved.provider == provider
            && self.folder_identity(provider, saved.folder.as_deref()) == wanted
    }

    /// The account of this tool that uses this folder.
    #[must_use]
    pub fn account_for(&self, provider: Provider, folder: Option<&Path>) -> Option<&Account> {
        let wanted = self.folder_identity(provider, folder);
        self.accounts().iter().find(|account| {
            account.provider == provider
                && self.folder_identity(provider, account.folder.as_deref()) == wanted
        })
    }

    /// Whether a search may ask about this folder: it is no account yet, was never removed, and
    /// asking about it never may have cost something.
    #[must_use]
    pub fn is_new(&self, provider: Provider, folder: Option<&Path>) -> bool {
        let wanted = self.folder_identity(provider, folder);
        self.account_for(provider, folder).is_none()
            && !self
                .file
                .removed
                .iter()
                .chain(&self.file.costly)
                .any(|saved| self.is_same(provider, saved, &wanted))
    }

    /// Whether the person removed the account of this folder.
    #[must_use]
    pub fn was_removed(&self, provider: Provider, folder: Option<&Path>) -> bool {
        let wanted = self.folder_identity(provider, folder);
        self.file
            .removed
            .iter()
            .any(|saved| self.is_same(provider, saved, &wanted))
    }

    /// The folders without an account where asking may have cost something.
    #[must_use]
    pub fn costly(&self) -> Vec<PathBuf> {
        self.paths(&self.file.costly)
    }

    /// The folders for which the last search got no clear answer about a sign-in.
    #[must_use]
    pub fn unchecked(&self) -> Vec<PathBuf> {
        self.paths(&self.file.unchecked)
    }

    fn paths(&self, saved: &[Saved]) -> Vec<PathBuf> {
        saved
            .iter()
            .map(|saved| {
                let folder = saved.folder.clone();
                folder.unwrap_or_else(|| default_folder(saved.provider, &self.home))
            })
            .collect()
    }

    /// Remembers that asking about a folder that is no account may have cost something. Kept at once,
    /// saved or not, like a pause. See [`Self::retry_save`].
    pub fn set_costly(
        &mut self,
        provider: Provider,
        folder: Option<&Path>,
    ) -> Result<(), AccountError> {
        let mut next = self.file.clone();
        next.costly.push(Saved {
            provider,
            folder: folder.map(Path::to_path_buf),
        });
        self.file.clone_from(&next);
        let saved = self.save(next);
        self.unsaved |= saved.is_err();
        saved
    }

    /// Whether no other account fits.
    #[must_use]
    pub fn full(&self) -> bool {
        self.accounts().len() >= MAX_ACCOUNTS
    }

    /// Whether the first search has run.
    #[must_use]
    pub fn searched(&self) -> bool {
        self.file.searched
    }

    /// Remembers that a search has run, and which folders it got no clear answer about. Kept at
    /// once, saved or not. See [`Self::retry_save`].
    pub fn finish_search(
        &mut self,
        unchecked: Vec<(Provider, Option<PathBuf>)>,
    ) -> Result<(), AccountError> {
        let mut next = self.file.clone();
        next.searched = true;
        next.unchecked = unchecked
            .into_iter()
            // The person may have added it since it was asked about.
            .filter(|(provider, folder)| self.is_new(*provider, folder.as_deref()))
            .map(|(provider, folder)| Saved { provider, folder })
            .collect();
        self.file.clone_from(&next);
        let saved = self.save(next);
        self.unsaved |= saved.is_err();
        saved
    }

    /// Adds a sign-in a search found, under the next free name of its tool. `usage_billed`: asking
    /// about it may have cost something, so it is not read again until the person says so.
    pub fn add_found(
        &mut self,
        provider: Provider,
        folder: Option<&Path>,
        usage_billed: bool,
    ) -> Result<Account, AccountError> {
        let base = tool_name(provider);
        let name = (1..=MAX_ACCOUNTS + 1)
            .map(|number| match number {
                1 => base.to_string(),
                _ => format!("{base} {number}"),
            })
            .find(|name| {
                !self
                    .accounts()
                    .iter()
                    .any(|account| account.name.eq_ignore_ascii_case(name))
            })
            .ok_or(AccountError::Failed)?;
        self.insert(Account {
            id: new_id()?,
            provider,
            name,
            folder: folder.map(Path::to_path_buf),
            usage_enabled: true,
            alerts_enabled: false,
            usage_billed,
            found: true,
            alerts_asked: false,
        })
    }

    fn insert(&mut self, account: Account) -> Result<Account, AccountError> {
        let wanted = self.folder_identity(account.provider, account.folder.as_deref());
        if self
            .account_for(account.provider, account.folder.as_deref())
            .is_some()
        {
            return Err(AccountError::FolderUsed);
        }
        if self.full() {
            return Err(AccountError::Failed);
        }
        let mut next = self.file.clone();
        // Added again: a later removal is what counts then.
        next.removed
            .retain(|saved| !self.is_same(account.provider, saved, &wanted));
        next.costly
            .retain(|saved| !self.is_same(account.provider, saved, &wanted));
        next.unchecked
            .retain(|saved| !self.is_same(account.provider, saved, &wanted));
        next.accounts.push(account.clone());
        self.save(next)?;
        Ok(account)
    }

    /// Adds an account. One folder is one account.
    pub fn add(
        &mut self,
        provider: Provider,
        name: &str,
        folder: Option<&str>,
    ) -> Result<Account, AccountError> {
        let name = clean_name(name)?;
        let folder = folder.map(str::trim).filter(|path| !path.is_empty());
        let folder = match folder {
            None => None,
            Some(path) => {
                let path = PathBuf::from(path);
                if !path.is_absolute() || !path.is_dir() {
                    return Err(AccountError::FolderMissing);
                }
                Some(path)
            }
        };
        self.insert(Account {
            id: new_id()?,
            provider,
            name,
            folder,
            usage_enabled: true,
            alerts_enabled: false,
            usage_billed: false,
            found: false,
            alerts_asked: false,
        })
    }

    pub fn update(
        &mut self,
        id: &str,
        name: &str,
        usage_enabled: bool,
        alerts_enabled: bool,
    ) -> Result<(), AccountError> {
        let name = clean_name(name)?;
        let mut next = self.file.clone();
        let account = next
            .accounts
            .iter_mut()
            .find(|account| account.id == id)
            .ok_or(AccountError::Unknown)?;
        account.name = name;
        account.usage_enabled = usage_enabled;
        account.alerts_enabled = alerts_enabled;
        account.alerts_asked |= alerts_enabled;
        self.save(next)
    }

    pub fn set_alerts(&mut self, id: &str, enabled: bool) -> Result<(), AccountError> {
        let account = self.get(id).ok_or(AccountError::Unknown)?.clone();
        self.update(id, &account.name, account.usage_enabled, enabled)
    }

    /// A billed read is remembered at once, saved or not. See [`Self::retry_save`].
    pub fn set_billed(&mut self, id: &str, billed: bool) -> Result<(), AccountError> {
        let mut next = self.file.clone();
        let account = next
            .accounts
            .iter_mut()
            .find(|account| account.id == id)
            .ok_or(AccountError::Unknown)?;
        if account.usage_billed == billed {
            return Ok(());
        }
        account.usage_billed = billed;
        if billed {
            self.file.clone_from(&next);
        }
        let saved = self.save(next);
        self.unsaved |= billed && saved.is_err();
        saved
    }

    /// Saves a pause or a possible charge that could not be saved before, if there is one. Until
    /// then, a restart forgets it and allows one more read.
    pub fn retry_save(&mut self) {
        if self.unsaved {
            // A failure is tried again at the next call.
            let _ = self.save(self.file.clone());
        }
    }

    /// Forgets an account and remembers its folder, so that no search brings it back.
    pub fn remove(&mut self, id: &str) -> Result<(), AccountError> {
        let account = self.get(id).ok_or(AccountError::Unknown)?;
        let gone = Saved {
            provider: account.provider,
            folder: account.folder.clone(),
        };
        let mut next = self.file.clone();
        next.accounts.retain(|account| account.id != id);
        next.hook_upgrades.remove(id);
        next.removed.push(gone);
        self.save(next)
    }

    /// Writes `next` and adopts it only if the write succeeded.
    fn save(&mut self, next: File) -> Result<(), AccountError> {
        let dir = self.dir.as_deref().ok_or(AccountError::Failed)?;
        write_atomic(dir, &next).map_err(|_| AccountError::Failed)?;
        self.file = next;
        self.unsaved = false;
        Ok(())
    }
}

fn write_atomic(dir: &Path, file: &File) -> io::Result<()> {
    let mut bytes = serde_json::to_vec_pretty(file)?;
    bytes.push(b'\n');
    if bytes.len() as u64 > MAX_BYTES {
        return Err(io::Error::other("the account list is too long"));
    }
    fs::create_dir_all(dir)?;
    let tmp = dir.join(TMP);
    let mut handle = fs::File::create(&tmp)?;
    handle.write_all(&bytes)?;
    handle.sync_all()?;
    drop(handle);
    fs::rename(&tmp, dir.join(FILE))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folders() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let root = tempfile::tempdir().unwrap();
        let data = root.path().join("data");
        let home = root.path().join("home");
        fs::create_dir_all(&home).unwrap();
        (root, data, home)
    }

    #[test]
    fn two_accounts_of_one_tool_are_kept_apart_and_survive_a_restart() {
        let (root, data, home) = folders();
        let second = root.path().join("second");
        fs::create_dir_all(&second).unwrap();
        let mut store = AccountStore::open(Some(&data), &home);
        let work = store.add(Provider::Claude, " Work ", None).unwrap();
        let play = store
            .add(Provider::Claude, "Home", second.to_str())
            .unwrap();
        assert_ne!(work.id, play.id);
        assert_eq!(work.name, "Work");
        assert_eq!(store.config_dir(&work), home.join(".claude"));
        assert_eq!(store.config_dir(&play), second);
        assert!(
            work.usage_enabled && !work.alerts_enabled,
            "alerts are opt-in"
        );

        let again = AccountStore::open(Some(&data), &home);
        assert_eq!(again.accounts(), [work, play]);
    }

    #[test]
    fn one_folder_is_one_account_however_it_is_spelled() {
        let (_root, data, home) = folders();
        let claude = home.join(".claude");
        fs::create_dir_all(&claude).unwrap();
        let mut store = AccountStore::open(Some(&data), &home);
        store.add(Provider::Claude, "Work", None).unwrap();
        for spelling in [claude.clone(), claude.join(".")] {
            assert_eq!(
                store.add(Provider::Claude, "Again", spelling.to_str()),
                Err(AccountError::FolderUsed)
            );
        }
        // The same folder for another tool is another account.
        store
            .add(Provider::Codex, "Other", claude.to_str())
            .unwrap();
    }

    #[test]
    fn refuses_bad_names_and_folders() {
        let (root, data, home) = folders();
        let mut store = AccountStore::open(Some(&data), &home);
        for name in ["", "   ", "seventeen letters", "a\nb"] {
            assert_eq!(
                store.add(Provider::Claude, name, None),
                Err(AccountError::InvalidName),
                "{name:?}"
            );
        }
        let missing = root.path().join("nope");
        for folder in [missing.to_str().unwrap(), "relative"] {
            assert_eq!(
                store.add(Provider::Claude, "Work", Some(folder)),
                Err(AccountError::FolderMissing)
            );
        }
        assert!(store.accounts().is_empty());
    }

    #[test]
    fn found_accounts_are_named_by_their_tool_and_one_folder_is_one_account() {
        let (root, data, home) = folders();
        let claude = home.join(".claude");
        let second = root.path().join("second");
        for folder in [&claude, &second] {
            fs::create_dir_all(folder).unwrap();
        }
        let mut store = AccountStore::open(Some(&data), &home);
        let first = store.add_found(Provider::Claude, None, false).unwrap();
        assert!(!store.is_new(Provider::Claude, Some(&claude.join("."))));
        let next = store
            .add_found(Provider::Claude, Some(&second), true)
            .unwrap();
        let codex = store.add_found(Provider::Codex, None, false).unwrap();
        assert_eq!(
            [&first.name, &next.name, &codex.name],
            ["Claude", "Claude 2", "Codex"]
        );
        assert!(first.found && first.usage_enabled && !first.alerts_enabled);
        assert!(next.usage_billed && !first.usage_billed);
        assert_eq!(
            store.add_found(Provider::Claude, Some(&claude), false),
            Err(AccountError::FolderUsed)
        );
    }

    #[test]
    fn a_removed_folder_is_not_found_again_but_can_be_added_by_hand() {
        let (_root, data, home) = folders();
        let claude = home.join(".claude");
        fs::create_dir_all(&claude).unwrap();
        let mut store = AccountStore::open(Some(&data), &home);
        let found = store.add_found(Provider::Claude, None, false).unwrap();
        store.remove(&found.id).unwrap();

        let mut store = AccountStore::open(Some(&data), &home);
        for spelling in [None, Some(claude.clone())] {
            assert!(!store.is_new(Provider::Claude, spelling.as_deref()));
        }
        // The same folder of the other tool was not removed.
        assert!(store.is_new(Provider::Codex, Some(&claude)));
        let again = store.add(Provider::Claude, "Mine", None).unwrap();
        assert!(!again.found);
        store.remove(&again.id).unwrap();
        assert!(!store.is_new(Provider::Claude, None));
    }

    #[test]
    fn removed_folders_stay_removed_however_many_there_are() {
        let (root, data, home) = folders();
        let gone: Vec<PathBuf> = (0..70)
            .map(|number| root.path().join(format!("gone-{number}")))
            .collect();
        let mut store = AccountStore::open(Some(&data), &home);
        for folder in &gone {
            let found = store
                .add_found(Provider::Claude, Some(folder), false)
                .unwrap();
            store.remove(&found.id).unwrap();
        }
        let store = AccountStore::open(Some(&data), &home);
        for folder in &gone {
            assert!(!store.is_new(Provider::Claude, Some(folder)), "{folder:?}");
        }
    }

    #[test]
    fn a_long_list_is_still_read_and_one_too_long_to_read_is_never_written() {
        let (root, data, home) = folders();
        fs::create_dir_all(&data).unwrap();
        let gone = |number: usize| root.path().join(format!("{number}-{}", "x".repeat(150)));
        let list = |removed: Vec<PathBuf>| {
            let removed: Vec<_> = removed
                .iter()
                .map(|folder| serde_json::json!({"provider": "claude", "folder": folder}))
                .collect();
            let file = serde_json::json!({"version": 1, "accounts": [], "removed": removed});
            fs::write(data.join(FILE), file.to_string()).unwrap();
            AccountStore::open(Some(&data), &home)
        };
        // Over 64 KiB.
        let store = list((0..600).map(gone).collect());
        assert!(!store.is_new(Provider::Claude, Some(&gone(0))));

        // Nearly as much as is read back: what would pass it is refused.
        let filler = root.path().join("y".repeat(1024 * 1024 - 600));
        let mut store = list(vec![filler.clone()]);
        let more = root.path().join("z".repeat(1000));
        assert_eq!(
            store.add_found(Provider::Claude, Some(&more), false),
            Err(AccountError::Failed)
        );
        let again = AccountStore::open(Some(&data), &home);
        assert!(!again.is_new(Provider::Claude, Some(&filler)));
    }

    #[test]
    fn a_search_leaves_hand_added_accounts_and_is_remembered() {
        let (_root, data, home) = folders();
        fs::create_dir_all(&data).unwrap();
        // As saved before accounts could be found.
        let old = serde_json::json!({"version": 1, "accounts": [{
            "id": "0123456789abcdef", "provider": "claude", "name": "Work", "folder": null,
            "usageEnabled": false, "alertsEnabled": true,
        }]});
        fs::write(data.join(FILE), old.to_string()).unwrap();
        let mut store = AccountStore::open(Some(&data), &home);
        let before = store.accounts().to_vec();
        assert!(!store.searched() && !store.is_new(Provider::Claude, None));
        store.finish_search(Vec::new()).unwrap();

        let again = AccountStore::open(Some(&data), &home);
        assert!(again.searched());
        assert_eq!(again.accounts(), before);
        assert!(!before[0].found);
    }

    #[test]
    fn alerts_are_asked_about_until_they_were_turned_on_once() {
        let (_root, data, home) = folders();
        let mut store = AccountStore::open(Some(&data), &home);
        let found = store.add_found(Provider::Claude, None, false).unwrap();
        assert!(!found.alerts_asked);
        store.set_alerts(&found.id, true).unwrap();
        store.set_alerts(&found.id, false).unwrap();
        assert!(store.get(&found.id).unwrap().alerts_asked);
    }

    #[test]
    fn a_broken_file_is_set_aside_and_a_hostile_id_is_dropped() {
        let (_root, data, home) = folders();
        fs::create_dir_all(&data).unwrap();
        fs::write(data.join(FILE), "not json").unwrap();
        let store = AccountStore::open(Some(&data), &home);
        assert!(store.accounts().is_empty());
        let aside = fs::read_dir(&data)
            .unwrap()
            .flatten()
            .find(|e| e.file_name().to_string_lossy().contains("unreadable"));
        assert_eq!(
            fs::read_to_string(aside.unwrap().path()).unwrap(),
            "not json"
        );

        let hostile = serde_json::json!({"version": 1, "accounts": [{
            "id": "x'; calc; '", "provider": "claude", "name": "Work", "folder": null,
            "usageEnabled": true, "alertsEnabled": true,
        }]});
        fs::write(data.join(FILE), hostile.to_string()).unwrap();
        assert!(AccountStore::open(Some(&data), &home).accounts().is_empty());
    }
}
