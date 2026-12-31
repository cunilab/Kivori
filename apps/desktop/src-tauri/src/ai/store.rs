//! The account list, `ai-accounts.json`. It holds names and folder paths, never a secret.

use std::collections::HashSet;
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::model::{Account, Provider, NAME_MAX};
use super::now_ms;

const FILE: &str = "ai-accounts.json";
const EXTRA: &str = "ai-accounts-extra.json";
/// A longer file is set aside as unreadable, so none is written. It holds thousands of removed
/// folders: every one is kept.
const MAX_BYTES: u64 = 1024 * 1024;
const MAX_ACCOUNTS: usize = 12;
const ID_BYTES: usize = 8;

/// Why an account change was refused. [`AccountError::code`] is what the webview translates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccountError {
    InvalidName,
    NameUsed,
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
            Self::NameUsed => "nameUsed",
            Self::FolderUsed => "folderUsed",
            Self::FolderMissing => "folderMissing",
            Self::Unknown => "unknownAccount",
            Self::DeviceDisconnected => "deviceDisconnected",
            Self::Failed => "failed",
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
struct File {
    version: u32,
    accounts: Vec<Account>,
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    commit: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    order: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    opencode_plugin: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    unknown: Vec<Unknown>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pending: Option<Box<File>>,
}

/// A folder of one tool, as saved.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Saved {
    provider: Provider,
    /// `None` = the tool's own default folder.
    folder: Option<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Unknown {
    list: String,
    entry: serde_json::Value,
}

impl File {
    fn empty() -> Self {
        Self {
            version: 1,
            ..Self::default()
        }
    }

    fn partition(&self, extra: bool) -> Self {
        let keep = |provider: Provider| provider.single_account() == extra;
        let saved = |entries: &[Saved]| {
            entries
                .iter()
                .filter(|entry| keep(entry.provider))
                .cloned()
                .collect()
        };
        Self {
            accounts: self
                .accounts
                .iter()
                .filter(|account| keep(account.provider))
                .cloned()
                .collect(),
            searched: !extra && self.searched,
            removed: saved(&self.removed),
            costly: saved(&self.costly),
            unchecked: saved(&self.unchecked),
            order: if extra && self.accounts.iter().any(|account| keep(account.provider)) {
                self.accounts
                    .iter()
                    .map(|account| account.id.clone())
                    .collect()
            } else {
                Vec::new()
            },
            opencode_plugin: self.opencode_plugin.clone().filter(|_| extra),
            unknown: if extra {
                self.unknown.clone()
            } else {
                Vec::new()
            },
            ..Self::empty()
        }
    }
}

/// The accounts and where they are saved.
#[derive(Debug)]
pub struct AccountStore {
    /// `None` = nowhere to save; every change then fails.
    dir: Option<PathBuf>,
    home: PathBuf,
    /// What is saved.
    file: File,
    /// The extra file's committed state, used if a combined write does not commit.
    saved_extra: File,
    /// A pause or a possible charge that is kept here but could not be saved yet.
    unsaved: bool,
}

/// The folder a tool uses when nothing tells it otherwise.
#[must_use]
pub fn default_folder(provider: Provider, home: &Path) -> PathBuf {
    home.join(match provider {
        Provider::Claude => ".claude",
        Provider::Codex => ".codex",
        Provider::Antigravity => ".gemini",
        Provider::OpenCode => ".config/opencode",
    })
}

/// The start of the name of a found account.
const fn tool_name(provider: Provider) -> &'static str {
    match provider {
        Provider::Claude => "Claude",
        Provider::Codex => "Codex",
        Provider::Antigravity => "Antigravity",
        Provider::OpenCode => "OpenCode",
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
            file: File::empty(),
            saved_extra: File::empty(),
            unsaved: false,
        };
        let Some(dir) = dir else { return store };
        let (mut legacy, legacy_writable) = read_file(dir, FILE);
        let (mut extra, extra_writable) = read_file(dir, EXTRA);
        if !legacy_writable || !extra_writable {
            store.dir = None;
        }
        let pending = extra.pending.take();
        if let Some(pending) = pending {
            if pending.commit == legacy.commit && legacy.commit.is_some() {
                extra = *pending;
                extra.commit = None;
                // Resolve this before an old build has a chance to write away the commit field.
                if extra_writable && write_atomic(dir, EXTRA, &extra).is_err() {
                    store.dir = None;
                }
            }
        }
        legacy.commit = None;
        let migrate = legacy != legacy.partition(false);
        store.saved_extra.clone_from(&extra);
        legacy.accounts.append(&mut extra.accounts);
        legacy.removed.append(&mut extra.removed);
        legacy.costly.append(&mut extra.costly);
        legacy.unchecked.append(&mut extra.unchecked);
        legacy.unknown.append(&mut extra.unknown);
        legacy.opencode_plugin = extra.opencode_plugin;
        let mut ids = HashSet::new();
        let mut names = HashSet::new();
        legacy.accounts.retain_mut(|account| {
            if !valid_id(&account.id)
                || clean_name(&account.name).is_err()
                || !ids.insert(account.id.clone())
            {
                return false;
            }
            let original = account.name.trim();
            if names.insert(original.to_ascii_lowercase()) {
                return true;
            }
            for number in 2.. {
                let suffix = format!(" {number}");
                let base: String = original.chars().take(NAME_MAX - suffix.len()).collect();
                let name = format!("{base}{suffix}");
                if names.insert(name.to_ascii_lowercase()) {
                    account.name = name;
                    break;
                }
            }
            true
        });
        if !extra.order.is_empty() {
            legacy.accounts.sort_by_key(|account| {
                extra
                    .order
                    .iter()
                    .position(|id| id == &account.id)
                    .unwrap_or(usize::MAX)
            });
        }
        store.file = legacy;
        if migrate && store.save(store.file.clone()).is_err() {
            store.unsaved = true;
        }
        store
    }

    #[must_use]
    pub fn accounts(&self) -> &[Account] {
        &self.file.accounts[..self.file.accounts.len().min(MAX_ACCOUNTS)]
    }

    #[must_use]
    pub fn get(&self, id: &str) -> Option<&Account> {
        self.accounts().iter().find(|account| account.id == id)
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
        if provider.single_account() {
            return provider.token().to_string();
        }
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
        self.check_name(&account.name, None)?;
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
        if self
            .file
            .accounts
            .iter()
            .any(|saved| saved.id == account.id)
        {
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
        self.check_name(&name, Some(id))?;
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

    fn check_name(&self, name: &str, except: Option<&str>) -> Result<(), AccountError> {
        if self.file.accounts.iter().any(|account| {
            Some(account.id.as_str()) != except && account.name.trim().eq_ignore_ascii_case(name)
        }) {
            return Err(AccountError::NameUsed);
        }
        Ok(())
    }

    pub fn set_alerts(&mut self, id: &str, enabled: bool) -> Result<(), AccountError> {
        let mut next = self.file.clone();
        let account = next
            .accounts
            .iter_mut()
            .find(|account| account.id == id)
            .ok_or(AccountError::Unknown)?;
        account.alerts_enabled = enabled;
        account.alerts_asked |= enabled;
        if !enabled && account.provider == Provider::OpenCode {
            next.opencode_plugin = None;
        }
        self.save(next)
    }

    pub fn opencode_plugin(&self) -> Option<&Path> {
        self.file.opencode_plugin.as_deref()
    }

    /// Record the reviewed path before writing the plugin, so a restart can always find it.
    pub fn remember_opencode_plugin(&mut self, path: &Path) -> Result<(), AccountError> {
        if self.opencode_plugin() == Some(path) {
            return Ok(());
        }
        let mut next = self.file.clone();
        next.opencode_plugin = Some(path.to_path_buf());
        self.save(next)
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
        if gone.provider == Provider::OpenCode {
            next.opencode_plugin = None;
        }
        next.removed.push(gone);
        self.save(next)
    }

    /// Writes `next` and adopts it only if the write succeeded.
    fn save(&mut self, next: File) -> Result<(), AccountError> {
        let dir = self.dir.as_deref().ok_or(AccountError::Failed)?;
        let mut legacy = next.partition(false);
        let mut extra = next.partition(true);
        let extra_changed = extra != self.saved_extra;
        if extra_changed {
            // The old build ignores the commit marker. Until it is published, reopening uses the
            // previous extra file. The staging write keeps both versions in a single atomic file.
            legacy.commit = Some(new_id()?);
            extra.commit.clone_from(&legacy.commit);
            let mut staged = self.saved_extra.clone();
            staged.pending = Some(Box::new(extra.clone()));
            write_atomic(dir, EXTRA, &staged).map_err(|_| AccountError::Failed)?;
        }
        write_atomic(dir, FILE, &legacy).map_err(|_| AccountError::Failed)?;
        if extra_changed {
            extra.commit = None;
            if write_atomic(dir, EXTRA, &extra).is_err() {
                // The commit is already visible. Finish this before writing away its marker.
                self.dir = None;
            }
            self.saved_extra = extra;
        }
        self.file = next;
        self.unsaved = false;
        Ok(())
    }
}

fn read_file(dir: &Path, name: &str) -> (File, bool) {
    let path = dir.join(name);
    let read = || -> io::Result<Vec<u8>> {
        let handle = fs::File::open(&path)?;
        if !handle.metadata()?.is_file() {
            return Err(io::Error::other("the account list is not a file"));
        }
        let mut bytes = Vec::new();
        handle.take(MAX_BYTES + 1).read_to_end(&mut bytes)?;
        Ok(bytes)
    };
    let bytes = match read() {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return (File::empty(), true),
        Err(_) => return (File::empty(), false),
    };
    if bytes.len() as u64 <= MAX_BYTES {
        if let Ok(mut document) = serde_json::from_slice::<serde_json::Value>(&bytes) {
            match document.get("version").and_then(serde_json::Value::as_u64) {
                Some(1) => {
                    let mut unknown = Vec::new();
                    for list in ["accounts", "removed", "costly", "unchecked"] {
                        if let Some(entries) = document
                            .get_mut(list)
                            .and_then(serde_json::Value::as_array_mut)
                        {
                            entries.retain(|entry| {
                                let unsupported = entry
                                    .get("provider")
                                    .and_then(serde_json::Value::as_str)
                                    .is_some_and(|token| Provider::from_token(token).is_none());
                                if unsupported {
                                    unknown.push(Unknown {
                                        list: list.into(),
                                        entry: entry.clone(),
                                    });
                                }
                                !unsupported
                            });
                        }
                    }
                    if let Ok(mut file) = serde_json::from_value::<File>(document) {
                        file.unknown.extend(unknown);
                        return (file, true);
                    }
                }
                Some(version) if version > 1 => return (File::empty(), false),
                _ => {}
            }
        }
    }
    let aside = path.with_extension(format!(
        "unreadable-{}-{}.json",
        now_ms(),
        new_id().unwrap_or_default()
    ));
    (
        File::empty(),
        !aside.exists() && fs::rename(path, aside).is_ok(),
    )
}

fn write_atomic(dir: &Path, name: &str, file: &File) -> io::Result<()> {
    let mut bytes = serde_json::to_vec_pretty(file)?;
    bytes.push(b'\n');
    if bytes.len() as u64 > MAX_BYTES {
        return Err(io::Error::other("the account list is too long"));
    }
    fs::create_dir_all(dir)?;
    let suffix = new_id().map_err(|_| io::Error::other("could not name a staged account list"))?;
    let tmp = dir.join(format!("{name}.{suffix}.tmp"));
    let mut handle = fs::File::create_new(&tmp)?;
    let result = handle.write_all(&bytes).and_then(|()| handle.sync_all());
    drop(handle);
    let result = result.and_then(|()| fs::rename(&tmp, dir.join(name)));
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_legacy_file_contains_only_tools_the_old_build_knows() {
        let (_root, data, home) = folders();
        let mut store = AccountStore::open(Some(&data), &home);
        let codex = store.add(Provider::Codex, "Work", None).unwrap();
        let open = store.add(Provider::OpenCode, "OpenCode", None).unwrap();
        let agy = store
            .add(Provider::Antigravity, "Antigravity", None)
            .unwrap();
        store.remove(&agy.id).unwrap();
        store.set_costly(Provider::Antigravity, None).unwrap();
        store
            .finish_search(vec![(Provider::Antigravity, Some(home.clone()))])
            .unwrap();
        let legacy = fs::read_to_string(data.join(FILE)).unwrap();
        assert!(!legacy.contains("\"opencode\"") && !legacy.contains("\"antigravity\""));
        let reopened = AccountStore::open(Some(&data), &home);
        assert_eq!(reopened.accounts(), [codex, open]);
        assert!(reopened.was_removed(Provider::Antigravity, None));
    }

    #[test]
    fn unknown_tools_do_not_hide_known_accounts() {
        let (_root, data, home) = folders();
        let mut store = AccountStore::open(Some(&data), &home);
        let codex = store.add(Provider::Codex, "Work", None).unwrap();
        let path = data.join(FILE);
        let mut file: serde_json::Value =
            serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        file["accounts"]
            .as_array_mut()
            .unwrap()
            .push(serde_json::json!({"provider": "future"}));
        file["removed"] = serde_json::json!([{"provider": "future", "folder": null}]);
        fs::write(path, file.to_string()).unwrap();
        assert_eq!(AccountStore::open(Some(&data), &home).accounts(), [codex]);
        assert!(!fs::read_to_string(data.join(FILE))
            .unwrap()
            .contains("future"));
        assert!(fs::read_to_string(data.join(EXTRA))
            .unwrap()
            .contains("future"));
    }

    #[test]
    fn a_mixed_build_file_moves_over_in_order_with_its_search_history() {
        let (_root, data, home) = folders();
        let mut store = AccountStore::open(Some(&data), &home);
        let a = store.add(Provider::Claude, "A", None).unwrap();
        let b = store.add(Provider::Antigravity, "B", None).unwrap();
        let c = store.add(Provider::Codex, "C", None).unwrap();
        let mut mixed = store.file.clone();
        mixed.searched = true;
        mixed.removed.push(Saved {
            provider: Provider::OpenCode,
            folder: None,
        });
        mixed.costly.push(Saved {
            provider: Provider::Codex,
            folder: None,
        });
        mixed.unchecked.push(Saved {
            provider: Provider::Antigravity,
            folder: None,
        });
        fs::remove_file(data.join(EXTRA)).unwrap();
        write_atomic(&data, FILE, &mixed).unwrap();
        let reopened = AccountStore::open(Some(&data), &home);
        assert_eq!(reopened.accounts(), [a.clone(), b.clone(), c.clone()]);
        assert!(reopened.searched() && reopened.was_removed(Provider::OpenCode, None));
        assert_eq!(reopened.costly(), [home.join(".codex")]);
        assert_eq!(reopened.unchecked(), [home.join(".gemini")]);
        let (legacy, _) = read_file(&data, FILE);
        assert_eq!(legacy.accounts, [a.clone(), c.clone()]);
        assert!(legacy.removed.is_empty() && legacy.unchecked.is_empty());
        assert_eq!(AccountStore::open(Some(&data), &home).accounts(), [a, b, c]);
    }

    #[test]
    fn one_file_can_be_missing_corrupt_or_newer_without_hiding_the_other() {
        for (bad, provider) in [(FILE, Provider::OpenCode), (EXTRA, Provider::Claude)] {
            for contents in [None, Some("broken"), Some(r#"{"version":2,"accounts":[]}"#)] {
                let (_root, data, home) = folders();
                let mut store = AccountStore::open(Some(&data), &home);
                let claude = store.add(Provider::Claude, "Claude", None).unwrap();
                let open = store.add(Provider::OpenCode, "OpenCode", None).unwrap();
                if let Some(contents) = contents {
                    fs::write(data.join(bad), contents).unwrap();
                } else {
                    fs::remove_file(data.join(bad)).unwrap();
                }
                let mut reopened = AccountStore::open(Some(&data), &home);
                assert_eq!(
                    reopened.accounts(),
                    [if provider == Provider::Claude {
                        claude
                    } else {
                        open
                    }]
                );
                if contents.is_some_and(|text| text.contains("version")) {
                    assert_eq!(
                        reopened.finish_search(Vec::new()),
                        Err(AccountError::Failed)
                    );
                    assert_eq!(
                        fs::read_to_string(data.join(bad)).unwrap(),
                        contents.unwrap()
                    );
                }
            }
        }
    }

    #[test]
    fn a_failed_commit_keeps_the_previous_list_and_a_published_commit_recovers() {
        let (_root, data, home) = folders();
        let mut store = AccountStore::open(Some(&data), &home);
        let open = store.add(Provider::OpenCode, "OpenCode", None).unwrap();
        let legacy = fs::read(data.join(FILE)).unwrap();
        // Make the second rename fail after the extra file has been staged.
        fs::remove_file(data.join(FILE)).unwrap();
        fs::create_dir(data.join(FILE)).unwrap();
        assert_eq!(
            store.update(&open.id, "Changed", true, false),
            Err(AccountError::Failed)
        );
        fs::remove_dir(data.join(FILE)).unwrap();
        fs::write(data.join(FILE), &legacy).unwrap();
        assert_eq!(AccountStore::open(Some(&data), &home).accounts(), [open]);
        let (extra, _) = read_file(&data, EXTRA);
        let mut legacy: File = serde_json::from_slice(&legacy).unwrap();
        legacy.commit = extra.pending.unwrap().commit;
        write_atomic(&data, FILE, &legacy).unwrap();
        let reopened = AccountStore::open(Some(&data), &home);
        assert_eq!(reopened.accounts()[0].name, "Changed");
        assert!(read_file(&data, EXTRA).0.pending.is_none());
    }

    #[test]
    fn account_names_ids_and_capacity_are_shared_across_files() {
        let (root, data, home) = folders();
        let mut store = AccountStore::open(Some(&data), &home);
        let old = store.add(Provider::Claude, "Work", None).unwrap();
        assert_eq!(
            store.add(Provider::OpenCode, "work", None),
            Err(AccountError::NameUsed)
        );
        let new = store.add(Provider::OpenCode, "OpenCode", None).unwrap();
        assert_ne!(old.id, new.id);
        assert_eq!(
            store.update(&new.id, "WORK", true, false),
            Err(AccountError::NameUsed)
        );
        for index in 2..MAX_ACCOUNTS {
            let folder = root.path().join(index.to_string());
            fs::create_dir(&folder).unwrap();
            store
                .add(
                    Provider::Claude,
                    &format!("Account {index}"),
                    folder.to_str(),
                )
                .unwrap();
        }
        let mut store = AccountStore::open(Some(&data), &home);
        assert_eq!(store.accounts().len(), MAX_ACCOUNTS);
        assert!(store.full());
        assert_eq!(
            store.add(Provider::Antigravity, "Antigravity", None),
            Err(AccountError::Failed)
        );
    }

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
    fn a_store_from_the_automatic_upgrade_build_loads_and_saves_without_a_journal() {
        let (_root, data, home) = folders();
        let mut store = AccountStore::open(Some(&data), &home);
        let account = store.add(Provider::Codex, "Work", None).unwrap();
        let path = data.join(FILE);
        let mut old: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        old["hook_upgrades"][&account.id] = serde_json::json!({
            "Writing": { "file": "hooks.json", "backup": "hooks.json.kivori-backup", "before": 42, "staged": 43 }
        });
        fs::write(&path, old.to_string()).unwrap();
        let mut reopened = AccountStore::open(Some(&data), &home);
        assert_eq!(reopened.accounts(), std::slice::from_ref(&account));
        reopened.set_alerts(&account.id, true).unwrap();
        let written: serde_json::Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
        assert!(written.get("hook_upgrades").is_none());
        assert_eq!(written["accounts"][0]["alertsEnabled"], true);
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
