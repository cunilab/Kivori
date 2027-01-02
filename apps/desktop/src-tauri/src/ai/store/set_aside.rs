//! The way back for entries an earlier start set aside because it did not know their tool.

use std::collections::HashSet;

use super::{
    clean_name, make_unique, merge_unique, valid_id, Account, AccountStore, Saved, Unknown,
};

impl AccountStore {
    /// Puts each set-aside entry that can be read now back on the list it came from. An account
    /// stays set aside while it cannot join: the list is full, the person has an account of that
    /// folder or removed it, or it does not pass the rules for ids and names. Returns whether
    /// anything came back.
    pub(super) fn bring_back(
        &mut self,
        ids: &mut HashSet<String>,
        names: &mut HashSet<String>,
    ) -> bool {
        let mut waiting = std::mem::take(&mut self.file.unknown);
        let before = waiting.len();
        // Folders first: a removal that was set aside keeps its account away too.
        waiting.retain(|unknown| !self.bring_back_folder(unknown));
        waiting.retain(|unknown| !self.bring_back_account(unknown, ids, names));
        let back = waiting.len() < before;
        self.file.unknown = waiting;
        back
    }

    fn bring_back_folder(&mut self, unknown: &Unknown) -> bool {
        let list = match unknown.list.as_str() {
            "removed" => &mut self.file.removed,
            "costly" => &mut self.file.costly,
            "unchecked" => &mut self.file.unchecked,
            _ => return false,
        };
        let Ok(saved) = serde_json::from_value::<Saved>(unknown.entry.clone()) else {
            return false;
        };
        merge_unique(list, vec![saved]);
        true
    }

    fn bring_back_account(
        &mut self,
        unknown: &Unknown,
        ids: &mut HashSet<String>,
        names: &mut HashSet<String>,
    ) -> bool {
        if unknown.list != "accounts" {
            return false;
        }
        let Ok(mut account) = serde_json::from_value::<Account>(unknown.entry.clone()) else {
            return false;
        };
        let folder = account.folder.as_deref();
        if self.full()
            || !valid_id(&account.id)
            || clean_name(&account.name).is_err()
            || self.account_for(account.provider, folder).is_some()
            || self.was_removed(account.provider, folder)
            || !ids.insert(account.id.clone())
        {
            return false;
        }
        make_unique(&mut account.name, names);
        self.file.accounts.push(account);
        true
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;

    use serde_json::{json, Value};

    use super::super::tests::folders;
    use super::super::{AccountStore, EXTRA, FILE, MAX_ACCOUNTS};
    use crate::ai::model::{Account, Provider};

    fn account(id: &str, provider: &str, name: &str, folder: Option<&Path>) -> Value {
        json!({
            "id": id, "provider": provider, "name": name, "folder": folder,
            "usageEnabled": true, "alertsEnabled": true, "usageBilled": false,
            "found": true, "alertsAsked": true,
        })
    }

    fn aside(list: &str, entry: Value) -> Value {
        json!({"list": list, "entry": entry})
    }

    const COPILOT: &str = "e235a48b432676b2";

    fn copilot() -> Value {
        aside("accounts", account(COPILOT, "copilot", "Copilot", None))
    }

    fn write(data: &Path, name: &str, document: &Value) {
        fs::create_dir_all(data).unwrap();
        fs::write(data.join(name), document.to_string()).unwrap();
    }

    fn read(data: &Path, name: &str) -> Value {
        serde_json::from_slice(&fs::read(data.join(name)).unwrap()).unwrap()
    }

    fn names(store: &AccountStore) -> Vec<&str> {
        store.accounts().iter().map(|a| a.name.as_str()).collect()
    }

    #[test]
    fn a_set_aside_account_comes_back_unchanged_and_last() {
        let (_root, data, home) = folders();
        let ids = [
            "1111111111111111",
            "2222222222222222",
            "3333333333333333",
            "4444444444444444",
        ];
        write(
            &data,
            FILE,
            &json!({"version": 1, "accounts": [
                account(ids[0], "claude", "Claude", None),
                account(ids[1], "codex", "Codex", None),
            ]}),
        );
        write(
            &data,
            EXTRA,
            &json!({"version": 1, "accounts": [
                account(ids[2], "antigravity", "Antigravity", None),
                account(ids[3], "opencode", "OpenCode", None),
            ], "order": ids, "unknown": [copilot()]}),
        );

        let store = AccountStore::open(Some(&data), &home);
        assert_eq!(
            names(&store),
            ["Claude", "Codex", "Antigravity", "OpenCode", "Copilot"]
        );
        assert_eq!(
            store.get(COPILOT),
            Some(&Account {
                id: COPILOT.into(),
                provider: Provider::Copilot,
                name: "Copilot".into(),
                folder: None,
                usage_enabled: true,
                alerts_enabled: true,
                usage_billed: false,
                found: true,
                alerts_asked: true,
            })
        );
        assert!(read(&data, EXTRA).get("unknown").is_none());
        let again = AccountStore::open(Some(&data), &home);
        assert_eq!(again.accounts(), store.accounts());
    }

    #[test]
    fn a_saved_place_in_the_order_is_kept_and_a_taken_name_gets_a_number() {
        let (_root, data, home) = folders();
        let first = "1111111111111111";
        write(
            &data,
            EXTRA,
            &json!({"version": 1, "accounts": [
                account(first, "opencode", "copilot", None),
            ], "order": [COPILOT, first], "unknown": [copilot()]}),
        );
        let store = AccountStore::open(Some(&data), &home);
        assert_eq!(names(&store), ["Copilot 2", "copilot"]);
        assert_eq!(store.accounts()[0].id, COPILOT);
    }

    #[test]
    fn set_aside_folders_return_from_either_file_and_the_rest_waits() {
        let (_root, data, home) = folders();
        let folder = |name: &str| json!({"provider": "copilot", "folder": home.join(name)});
        let future = aside("accounts", json!({"provider": "future", "id": "x"}));
        // Known tool, but no name: this build cannot read it.
        let broken = aside("accounts", json!({"provider": "copilot", "id": COPILOT}));
        let hostile = aside("accounts", account("x'; calc; '", "copilot", "Bad", None));
        let strange = aside("later", folder("later"));
        write(
            &data,
            FILE,
            &json!({"version": 1, "accounts": [], "unknown": [
                aside("removed", folder("removed")),
                future.clone(),
            ]}),
        );
        write(
            &data,
            EXTRA,
            &json!({"version": 1, "accounts": [], "unknown": [
                aside("costly", folder("costly")),
                aside("unchecked", folder("unchecked")),
                broken.clone(),
                hostile.clone(),
                strange.clone(),
            ]}),
        );

        for _ in 0..2 {
            let store = AccountStore::open(Some(&data), &home);
            assert!(store.accounts().is_empty());
            assert!(store.was_removed(Provider::Copilot, Some(&home.join("removed"))));
            assert_eq!(store.costly(), [home.join("costly")]);
            assert_eq!(store.unchecked(), [home.join("unchecked")]);
            let saved = read(&data, EXTRA);
            assert_eq!(
                saved["unknown"],
                json!([future, broken, hostile, strange]),
                "what stays is not changed"
            );
        }
    }

    #[test]
    fn the_persons_own_account_or_removal_of_that_folder_wins() {
        let newer = "1111111111111111";
        for removed in [false, true] {
            let (_root, data, home) = folders();
            let mut extra = json!({"version": 1, "accounts": [], "unknown": [copilot()]});
            // The same folder, written out in full.
            let default = home.join(".copilot");
            fs::create_dir_all(&default).unwrap();
            if removed {
                // Itself set aside, after the account it removed.
                extra["unknown"].as_array_mut().unwrap().push(aside(
                    "removed",
                    json!({"provider": "copilot", "folder": default}),
                ));
            } else {
                extra["accounts"] =
                    json!([account(newer, "copilot", "Mine", Some(default.as_path()))]);
            }
            write(&data, EXTRA, &extra);

            let store = AccountStore::open(Some(&data), &home);
            assert!(store.get(COPILOT).is_none(), "removed: {removed}");
            assert_eq!(store.accounts().len(), usize::from(!removed));
            assert_eq!(read(&data, EXTRA)["unknown"], json!([copilot()]));
        }
    }

    #[test]
    fn a_full_list_keeps_the_account_aside_until_there_is_room() {
        let (root, data, home) = folders();
        let full: Vec<Value> = (0..MAX_ACCOUNTS)
            .map(|index| {
                let folder = root.path().join(index.to_string());
                account(
                    &format!("{index:016x}"),
                    "codex",
                    &format!("Work {index}"),
                    Some(folder.as_path()),
                )
            })
            .collect();
        write(&data, FILE, &json!({"version": 1, "accounts": full}));
        write(
            &data,
            EXTRA,
            &json!({"version": 1, "accounts": [], "unknown": [copilot()]}),
        );
        let mut store = AccountStore::open(Some(&data), &home);
        assert_eq!(store.accounts().len(), MAX_ACCOUNTS);
        assert_eq!(read(&data, EXTRA)["unknown"], json!([copilot()]));

        store.remove(&format!("{:016x}", 0)).unwrap();
        let store = AccountStore::open(Some(&data), &home);
        assert_eq!(store.accounts().len(), MAX_ACCOUNTS);
        assert!(store.get(COPILOT).is_some());
    }

    /// Lets the saved list be read but not replaced, until dropped.
    #[cfg(windows)]
    fn block_replacing(data: &Path) -> Box<dyn std::any::Any> {
        use std::os::windows::fs::OpenOptionsExt;
        const SHARE_READ: u32 = 1;
        let held = fs::OpenOptions::new()
            .read(true)
            .share_mode(SHARE_READ)
            .open(data.join(EXTRA))
            .unwrap();
        Box::new(held)
    }

    #[cfg(unix)]
    fn block_replacing(data: &Path) -> Box<dyn std::any::Any> {
        use std::os::unix::fs::PermissionsExt;
        struct Blocked(std::path::PathBuf);
        impl Drop for Blocked {
            fn drop(&mut self) {
                let _ = fs::set_permissions(&self.0, fs::Permissions::from_mode(0o700));
            }
        }
        fs::set_permissions(data, fs::Permissions::from_mode(0o500)).unwrap();
        Box::new(Blocked(data.to_path_buf()))
    }

    #[test]
    fn a_return_that_cannot_be_saved_is_tried_again() {
        let (_root, data, home) = folders();
        write(
            &data,
            EXTRA,
            &json!({"version": 1, "accounts": [], "unknown": [copilot()]}),
        );
        let before = fs::read(data.join(EXTRA)).unwrap();

        let blocked = block_replacing(&data);
        let mut store = AccountStore::open(Some(&data), &home);
        assert!(store.get(COPILOT).is_some());
        assert_eq!(fs::read(data.join(EXTRA)).unwrap(), before);
        drop(blocked);

        store.retry_save();
        let saved = read(&data, EXTRA);
        assert_eq!(saved["accounts"][0]["id"], COPILOT);
        assert!(saved.get("unknown").is_none());
    }
}
