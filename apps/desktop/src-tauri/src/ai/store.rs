//! The account list, `ai-accounts.json`. It holds names and folder paths, never a secret.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::model::{Account, Provider, NAME_MAX};
use super::now_ms;

const FILE: &str = "ai-accounts.json";
const TMP: &str = "ai-accounts.json.tmp";
const MAX_BYTES: u64 = 64 * 1024;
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
            Self::Failed => "failed",
        }
    }
}

#[derive(Serialize, Deserialize)]
struct File {
    version: u32,
    accounts: Vec<Account>,
}

/// The accounts and where they are saved.
#[derive(Debug)]
pub struct AccountStore {
    /// `None` = nowhere to save; every change then fails.
    dir: Option<PathBuf>,
    home: PathBuf,
    accounts: Vec<Account>,
    /// A pause of usage reading that is kept here but could not be saved yet.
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

/// A form of a folder path that is equal for two spellings of one folder.
fn identity(path: &Path) -> String {
    let real = fs::canonicalize(path).unwrap_or_else(|_| path.components().collect());
    let text = real.to_string_lossy().into_owned();
    if cfg!(windows) {
        text.to_lowercase()
    } else {
        text
    }
}

fn valid_id(id: &str) -> bool {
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
            accounts: Vec::new(),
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
                for account in file.accounts.into_iter().take(MAX_ACCOUNTS) {
                    let sound = valid_id(&account.id)
                        && clean_name(&account.name).is_ok()
                        && store.get(&account.id).is_none();
                    if sound {
                        store.accounts.push(account);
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
        &self.accounts
    }

    #[must_use]
    pub fn get(&self, id: &str) -> Option<&Account> {
        self.accounts.iter().find(|account| account.id == id)
    }

    /// The folder this account's tool actually uses.
    #[must_use]
    pub fn config_dir(&self, account: &Account) -> PathBuf {
        account
            .folder
            .clone()
            .unwrap_or_else(|| default_folder(account.provider, &self.home))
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
        let account = Account {
            id: new_id()?,
            provider,
            name,
            folder,
            usage_enabled: true,
            alerts_enabled: false,
            usage_billed: false,
        };
        let wanted = identity(&self.config_dir(&account));
        if self
            .accounts
            .iter()
            .any(|other| other.provider == provider && identity(&self.config_dir(other)) == wanted)
        {
            return Err(AccountError::FolderUsed);
        }
        if self.accounts.len() >= MAX_ACCOUNTS {
            return Err(AccountError::Failed);
        }
        let mut next = self.accounts.clone();
        next.push(account.clone());
        self.save(next)?;
        Ok(account)
    }

    pub fn update(
        &mut self,
        id: &str,
        name: &str,
        usage_enabled: bool,
        alerts_enabled: bool,
    ) -> Result<(), AccountError> {
        let name = clean_name(name)?;
        let mut next = self.accounts.clone();
        let account = next
            .iter_mut()
            .find(|account| account.id == id)
            .ok_or(AccountError::Unknown)?;
        account.name = name;
        account.usage_enabled = usage_enabled;
        account.alerts_enabled = alerts_enabled;
        self.save(next)
    }

    pub fn set_alerts(&mut self, id: &str, enabled: bool) -> Result<(), AccountError> {
        let account = self.get(id).ok_or(AccountError::Unknown)?.clone();
        self.update(id, &account.name, account.usage_enabled, enabled)
    }

    /// A billed read is remembered at once, saved or not. See [`Self::retry_save`].
    pub fn set_billed(&mut self, id: &str, billed: bool) -> Result<(), AccountError> {
        let mut next = self.accounts.clone();
        let account = next
            .iter_mut()
            .find(|account| account.id == id)
            .ok_or(AccountError::Unknown)?;
        if account.usage_billed == billed {
            return Ok(());
        }
        account.usage_billed = billed;
        if billed {
            self.accounts.clone_from(&next);
        }
        let saved = self.save(next);
        self.unsaved |= billed && saved.is_err();
        saved
    }

    /// Saves a pause that could not be saved before, if there is one. Until then, a restart forgets
    /// it and allows one more read.
    pub fn retry_save(&mut self) {
        if self.unsaved {
            // A failure is tried again at the next call.
            let _ = self.save(self.accounts.clone());
        }
    }

    pub fn remove(&mut self, id: &str) -> Result<(), AccountError> {
        if self.get(id).is_none() {
            return Err(AccountError::Unknown);
        }
        let next = self
            .accounts
            .iter()
            .filter(|account| account.id != id)
            .cloned()
            .collect();
        self.save(next)
    }

    /// Writes `accounts` and adopts them only if the write succeeded.
    fn save(&mut self, accounts: Vec<Account>) -> Result<(), AccountError> {
        let dir = self.dir.as_deref().ok_or(AccountError::Failed)?;
        let file = File {
            version: 1,
            accounts,
        };
        write_atomic(dir, &file).map_err(|_| AccountError::Failed)?;
        self.accounts = file.accounts;
        self.unsaved = false;
        Ok(())
    }
}

fn write_atomic(dir: &Path, file: &File) -> io::Result<()> {
    let mut bytes = serde_json::to_vec_pretty(file)?;
    bytes.push(b'\n');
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
