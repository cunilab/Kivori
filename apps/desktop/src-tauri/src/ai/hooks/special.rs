//! Three tools with dedicated alert entries or files, independent of Claude and Codex's shared hook
//! groups.

use super::*;
use crate::ai::providers::{antigravity, copilot, opencode};

pub(super) const ENTRY: &str = "solmarin";

pub(super) fn load_target(target: &Target) -> Result<Loaded, HookError> {
    if target.provider == Provider::Antigravity {
        return load(&target.file);
    }
    // The plugin and Copilot's hooks file are files of their own. A person's link at this location
    // is never ours.
    if fs::symlink_metadata(&target.file).is_ok_and(|meta| meta.is_symlink()) {
        return Err(HookError::SettingsUnreadable);
    }
    if target.provider == Provider::Copilot {
        return load(&target.file);
    }
    load_raw(&target.file)
}

fn inspect(target: &Target, loaded: &Loaded) -> Result<(HookState, String), HookError> {
    if target.provider == Provider::Antigravity {
        let entry = antigravity::hook_entry(target, cfg!(windows))?;
        let state = match loaded.document.get(ENTRY) {
            None if legacy_names::has_old_entry(&loaded.document, target) => HookState::Outdated,
            None => HookState::NotInstalled,
            Some(old) if *old == entry => HookState::Installed,
            Some(old) if own_entry(old, target, SUBCOMMAND) => HookState::Outdated,
            Some(_) => return Err(HookError::SettingsUnreadable),
        };
        return Ok((state, json!({(ENTRY): entry}).to_string()));
    }
    if target.provider == Provider::Copilot {
        let document = copilot::hook_document(target)?;
        let state = match loaded.bytes {
            None if legacy_names::has_old_file(target) => HookState::Outdated,
            None => HookState::NotInstalled,
            Some(_) if loaded.document == document => HookState::Installed,
            Some(_) if copilot::own_document(&loaded.document, target) => HookState::Outdated,
            Some(_) if legacy_names::old_file_program(&loaded.document, target).is_some() => {
                HookState::Outdated
            }
            Some(_) => return Err(HookError::SettingsUnreadable),
        };
        let mut text = serde_json::to_string_pretty(&document).map_err(|_| HookError::Failed)?;
        text.push('\n');
        return Ok((state, text));
    }
    let plugin = opencode::plugin(&target.account_id, &target.endpoint, &target.program);
    let state = match loaded.bytes.as_deref() {
        None => HookState::NotInstalled,
        Some(old) if old == plugin.as_bytes() => HookState::Installed,
        Some(old) if own_plugin(old, target) => HookState::Outdated,
        Some(_) => return Err(HookError::SettingsUnreadable),
    };
    Ok((state, plugin))
}

/// Whether `value` is an entry the app wrote for this account, running `subcommand`.
pub(super) fn own_entry(value: &Value, target: &Target, subcommand: &str) -> bool {
    let Some(command) = value["PreInvocation"][0]["command"].as_str() else {
        return false;
    };
    let Some(old) = old_antigravity_target(command, target, subcommand, cfg!(windows)) else {
        return false;
    };
    antigravity::hook_entry(&old, cfg!(windows)).is_ok_and(|generated| {
        let generated = generated.to_string().replace(SUBCOMMAND, subcommand);
        serde_json::from_str::<Value>(&generated).is_ok_and(|generated| generated == *value)
    })
}

/// The program an entry of the app's runs.
pub(super) fn entry_program(value: &Value, target: &Target, subcommand: &str) -> Option<PathBuf> {
    let command = value["PreInvocation"][0]["command"].as_str()?;
    old_antigravity_target(command, target, subcommand, cfg!(windows)).map(|old| old.program)
}

fn old_antigravity_target(
    command: &str,
    target: &Target,
    subcommand: &str,
    windows: bool,
) -> Option<Target> {
    let arguments = format!(" {subcommand} antigravity {} ", target.account_id);
    let (program, endpoint) = if windows {
        let (program, rest) = command.strip_prefix("if exist \"")?.split_once('"')?;
        let endpoint = rest
            .split_once(&arguments)?
            .1
            .strip_prefix('"')?
            .split_once('"')?
            .0;
        (program.to_owned(), endpoint.to_owned())
    } else {
        let (program, rest) = shell_path(command.strip_prefix("if [ -x ")?)?;
        let (_, rest) = shell_path(rest.strip_prefix(" ]; then ")?)?;
        let (endpoint, _) = shell_path(rest.strip_prefix(&arguments)?)?;
        (program, endpoint)
    };
    Some(Target {
        program: program.into(),
        endpoint: endpoint.into(),
        ..target.clone()
    })
}

fn shell_path(mut quoted: &str) -> Option<(String, &str)> {
    quoted = quoted.strip_prefix('\'')?;
    let mut path = String::new();
    loop {
        let (part, rest) = quoted.split_once('\'')?;
        path.push_str(part);
        match rest.strip_prefix("\\''") {
            Some(more) => {
                path.push('\'');
                quoted = more;
            }
            None => return Some((path, rest)),
        }
    }
}

fn own_plugin(bytes: &[u8], target: &Target) -> bool {
    plugin_program(bytes, target).is_some()
}

/// The program named by a plugin the app wrote for this account, under either name.
pub(super) fn plugin_program(bytes: &[u8], target: &Target) -> Option<PathBuf> {
    let text = std::str::from_utf8(bytes).ok()?;
    let (_header, text) = text.split_once("\n// Desktop program: ")?;
    let (program, text) = text.split_once("\nconst endpointFile = ")?;
    let (path, _) = text.split_once(";\n")?;
    let path = serde_json::from_str::<PathBuf>(path).ok()?;
    let program = serde_json::from_str::<PathBuf>(program).ok()?;
    [
        opencode::plugin(&target.account_id, &path, &program),
        opencode::previous_plugin(&target.account_id, &path, &program),
        opencode::legacy_plugin(&target.account_id, &path, &program),
    ]
    .iter()
    .any(|ours| bytes == ours.as_bytes() || bytes == legacy_names::old_plugin(ours).as_bytes())
    .then_some(program)
}

pub(super) fn owns_plugin(target: &Target) -> Option<bool> {
    let loaded = load_target(target).ok()?;
    Some(
        loaded
            .bytes
            .as_deref()
            .is_some_and(|bytes| own_plugin(bytes, target)),
    )
}

fn saved_copy(target: &Target, loaded: &Loaded) -> PathBuf {
    if target.provider == Provider::OpenCode {
        if let Some(config) = loaded.path.ancestors().nth(3) {
            return backup_path(&config.join("solmarin-alert-plugin.js"));
        }
    }
    backup_path(&loaded.path)
}

pub(super) fn state(target: &Target) -> Result<HookState, HookError> {
    inspect(target, &load_target(target)?).map(|(state, _)| state)
}

fn review(target: &Target, loaded: &Loaded) -> Result<Preview, HookError> {
    let (state, lines) = inspect(target, loaded)?;
    let writes = state != HookState::Installed;
    let backup = (writes && loaded.bytes.is_some()).then(|| saved_copy(target, loaded));
    let fingerprint = fingerprint(loaded, &lines, backup.as_deref());
    Ok(Preview {
        file: loaded.path.clone(),
        backup,
        fingerprint,
        lines: if writes && target.provider == Provider::Antigravity {
            serde_json::to_string_pretty(
                &serde_json::from_str::<Value>(&lines).map_err(|_| HookError::Failed)?,
            )
            .map_err(|_| HookError::Failed)?
        } else if writes {
            lines
        } else {
            String::new()
        },
    })
}

pub(super) fn preview(target: &Target) -> Result<Preview, HookError> {
    review(target, &load_target(target)?)
}

pub(super) fn install(target: &Target, seen: &str) -> Result<(), HookError> {
    let loaded = load_target(target)?;
    let next = review(target, &loaded)?;
    if next.lines.is_empty() {
        return Ok(());
    }
    if next.fingerprint != seen {
        return Err(HookError::SettingsChanged);
    }
    if target.provider == Provider::Antigravity {
        let mut document = loaded.document.clone();
        if legacy_names::has_old_entry(&loaded.document, target) {
            if let Some(fields) = document.as_object_mut() {
                fields.shift_remove(legacy_names::ENTRY);
            }
        }
        document[ENTRY] = antigravity::hook_entry(target, cfg!(windows))?;
        return write(&target.file, &loaded, &document, next.backup.as_deref());
    }
    write_bytes(
        &target.file,
        &loaded,
        next.lines.as_bytes(),
        next.backup.as_deref(),
    )?;
    if target.provider == Provider::Copilot {
        legacy_names::remove_old_file(target)?;
    }
    Ok(())
}

pub(super) fn remove(target: &Target) -> Result<(), HookError> {
    if target.provider == Provider::OpenCode {
        legacy_names::remove_old_plugin(target)?;
    }
    if target.provider == Provider::Copilot {
        legacy_names::remove_old_file(target)?;
    }
    remove_one(target)
}

/// Removes what stands at `target`'s own place.
pub(super) fn remove_one(target: &Target) -> Result<(), HookError> {
    let loaded = load_target(target)?;
    if inspect(target, &loaded)?.0 == HookState::NotInstalled {
        return Ok(());
    }
    let backup = saved_copy(target, &loaded);
    if target.provider == Provider::Antigravity {
        let mut document = loaded.document.clone();
        let old = legacy_names::has_old_entry(&loaded.document, target);
        let fields = document
            .as_object_mut()
            .ok_or(HookError::SettingsUnreadable)?;
        fields.shift_remove(ENTRY);
        if old {
            fields.shift_remove(legacy_names::ENTRY);
        }
        return write(&target.file, &loaded, &document, Some(&backup));
    }
    copy_new(&loaded.path, &backup).map_err(|_| HookError::Failed)?;
    if !unchanged(&target.file, &loaded) || read_bytes(&backup).ok() != loaded.bytes {
        return Err(HookError::SettingsChanged);
    }
    let held = stage(&loaded.path, b"").map_err(|_| HookError::Failed)?;
    if fs::rename(&loaded.path, &held).is_err() {
        let _ = fs::remove_file(&held);
        return Err(HookError::Failed);
    }
    if read_bytes(&held).ok() != loaded.bytes {
        return if place_new(&held, &loaded.path).is_ok() {
            Err(HookError::SettingsChanged)
        } else {
            Err(HookError::NotRestored {
                file: loaded.path,
                backup: held,
            })
        };
    }
    fs::remove_file(held).map_err(|_| HookError::Failed)
}

#[cfg(test)]
#[test]
fn a_changed_antigravity_command_is_left_alone() {
    let dir = tempfile::tempdir().unwrap();
    let mut target = Target {
        provider: Provider::Antigravity,
        account_id: "0123456789abcdef".into(),
        file: dir.path().join("hooks.json"),
        program: dir.path().join("old Solmarin's program"),
        endpoint: dir.path().join("endpoint.json"),
        version: None,
    };
    install(&target, &preview(&target).unwrap().fingerprint).unwrap();
    target.program = dir.path().join("new Solmarin");
    assert_eq!(state(&target).unwrap(), HookState::Outdated);
    let changed = fs::read_to_string(&target.file)
        .unwrap()
        .replace("if ", "if  ");
    fs::write(&target.file, &changed).unwrap();
    assert!(matches!(
        preview(&target),
        Err(HookError::SettingsUnreadable)
    ));
    assert!(matches!(
        remove(&target),
        Err(HookError::SettingsUnreadable)
    ));
    assert_eq!(fs::read_to_string(&target.file).unwrap(), changed);
}

#[cfg(test)]
#[test]
fn removing_antigravity_keeps_the_order_of_the_other_entries() {
    let dir = tempfile::tempdir().unwrap();
    let target = Target {
        provider: Provider::Antigravity,
        account_id: "0123456789abcdef".into(),
        file: dir.path().join("hooks.json"),
        program: dir.path().join("Solmarin"),
        endpoint: dir.path().join("endpoint.json"),
        version: None,
    };
    let entry = antigravity::hook_entry(&target, cfg!(windows)).unwrap();
    fs::write(
        &target.file,
        json!({"first": {}, (ENTRY): entry, "second": {}, "third": {}}).to_string(),
    )
    .unwrap();
    remove(&target).unwrap();
    let loaded = load(&target.file).unwrap();
    let names: Vec<_> = loaded.document.as_object().unwrap().keys().collect();
    assert_eq!(names, ["first", "second", "third"]);
}

#[cfg(test)]
#[test]
fn a_plugin_updates_and_removes_only_the_file_solmarin_wrote() {
    let dir = tempfile::tempdir().unwrap();
    let mut target = Target {
        provider: Provider::OpenCode,
        account_id: "0123456789abcdef".into(),
        file: tool(Provider::OpenCode).hook_file(dir.path()),
        program: dir.path().join("old Solmarin"),
        endpoint: dir.path().join("endpoint.json"),
        version: None,
    };
    let review = preview(&target).unwrap();
    fs::create_dir_all(target.file.parent().unwrap()).unwrap();
    fs::write(&target.file, "export default { id: 'someone-else' };").unwrap();
    assert!(install(&target, &review.fingerprint).is_err());
    assert!(remove(&target).is_err());
    assert_eq!(
        fs::read_to_string(&target.file).unwrap(),
        "export default { id: 'someone-else' };"
    );
    fs::remove_file(&target.file).unwrap();
    let original = opencode::legacy_plugin(&target.account_id, &target.endpoint, &target.program);
    fs::write(&target.file, &original).unwrap();
    target.program = dir.path().join("new Solmarin");
    assert_eq!(state(&target).unwrap(), HookState::Outdated);
    let review = preview(&target).unwrap();
    let backup = review.backup.unwrap();
    install(&target, &review.fingerprint).unwrap();
    assert_eq!(fs::read_to_string(backup).unwrap(), original);
    let neighbor = target.file.with_file_name("notes.txt");
    fs::write(&neighbor, "personal").unwrap();
    remove(&target).unwrap();
    assert!(!target.file.exists());
    assert_eq!(fs::read_to_string(neighbor).unwrap(), "personal");
}

#[cfg(test)]
fn copilot_target(dir: &Path) -> Target {
    let provider = Provider::from_token("copilot").expect("Copilot is supported");
    Target {
        provider,
        account_id: "0123456789abcdef".into(),
        file: tool(provider).hook_file(dir),
        program: dir.join("old Solmarin's program"),
        endpoint: dir.join("endpoint.json"),
        version: None,
    }
}

#[cfg(test)]
#[test]
fn copilot_alerts_are_one_file_of_solmarins_own_that_cannot_block_a_tool() {
    let dir = tempfile::tempdir().unwrap();
    let mut target = copilot_target(dir.path());
    let hooks = dir.path().join("hooks");
    fs::create_dir_all(&hooks).unwrap();
    let personal = r#"{"version":1,"hooks":{"preToolUse":[{"type":"command","bash":"mine"}]}}"#;
    fs::write(hooks.join("personal.json"), personal).unwrap();

    assert_eq!(state(&target).unwrap(), HookState::NotInstalled);
    let review = preview(&target).unwrap();
    assert_eq!(review.backup, None);
    install(&target, &review.fingerprint).unwrap();
    assert_eq!(state(&target).unwrap(), HookState::Installed);

    let written: Value = serde_json::from_str(&fs::read_to_string(&target.file).unwrap()).unwrap();
    assert_eq!(written["version"], 1);
    let events: Vec<_> = written["hooks"].as_object().unwrap().keys().collect();
    assert_eq!(
        events,
        [
            "UserPromptSubmit",
            "Notification",
            "PostToolUse",
            "PostToolUseFailure",
            "Stop",
            "SubagentStop",
            "ErrorOccurred",
            "SessionEnd"
        ]
    );
    for event in events {
        assert_eq!(
            written["hooks"][event],
            json!([{
                "type": "command",
                "exec": target.program,
                "args": [SUBCOMMAND, "copilot", "0123456789abcdef", target.endpoint],
                "timeoutSec": 5,
            }]),
            "{event}"
        );
    }

    // Solmarin moved: its file is renewed, and the copy is one Copilot does not load.
    let old = fs::read_to_string(&target.file).unwrap();
    target.program = dir.path().join("new Solmarin");
    assert_eq!(state(&target).unwrap(), HookState::Outdated);
    let review = preview(&target).unwrap();
    let backup = review.backup.unwrap();
    assert_ne!(backup.extension().and_then(|e| e.to_str()), Some("json"));
    install(&target, &review.fingerprint).unwrap();
    assert_eq!(state(&target).unwrap(), HookState::Installed);
    assert_eq!(fs::read_to_string(backup).unwrap(), old);

    remove(&target).unwrap();
    assert!(!target.file.exists());
    assert_eq!(
        fs::read_to_string(hooks.join("personal.json")).unwrap(),
        personal
    );
    let loaded_by_copilot = fs::read_dir(&hooks)
        .unwrap()
        .filter(|entry| {
            let path = entry.as_ref().unwrap().path();
            path.extension().is_some_and(|e| e == "json")
        })
        .count();
    assert_eq!(loaded_by_copilot, 1);
}

#[cfg(test)]
#[test]
fn a_copilot_hooks_file_solmarin_did_not_write_is_left_alone() {
    let dir = tempfile::tempdir().unwrap();
    let target = copilot_target(dir.path());
    fs::create_dir_all(target.file.parent().unwrap()).unwrap();
    install(&target, &preview(&target).unwrap().fingerprint).unwrap();
    let ours = fs::read_to_string(&target.file).unwrap();
    let mut with_theirs: Value = serde_json::from_str(&ours).unwrap();
    with_theirs["hooks"]["preToolUse"] = json!([{"type": "command", "bash": "theirs"}]);
    for theirs in [
        "not json".to_string(),
        r#"{"version":1,"hooks":{}}"#.to_string(),
        with_theirs.to_string(),
        // Another account's file.
        ours.replace("0123456789abcdef", "fedcba9876543210"),
    ] {
        fs::write(&target.file, &theirs).unwrap();
        assert_eq!(
            preview(&target).err(),
            Some(HookError::SettingsUnreadable),
            "{theirs}"
        );
        assert_eq!(
            install(&target, "any").err(),
            Some(HookError::SettingsUnreadable)
        );
        assert_eq!(remove(&target).err(), Some(HookError::SettingsUnreadable));
        assert_eq!(fs::read_to_string(&target.file).unwrap(), theirs);
    }
}

#[cfg(test)]
#[test]
fn a_copilot_hooks_file_that_cannot_be_written_changes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let mut target = copilot_target(dir.path());
    let review = preview(&target).unwrap();
    FAIL_SETTINGS_STAGE.with(|fail| fail.set(true));
    assert!(install(&target, &review.fingerprint).is_err());
    assert!(!target.file.exists());

    install(&target, &review.fingerprint).unwrap();
    let old = fs::read_to_string(&target.file).unwrap();
    target.program = dir.path().join("new Solmarin");
    let review = preview(&target).unwrap();
    FAIL_SETTINGS_STAGE.with(|fail| fail.set(true));
    assert!(install(&target, &review.fingerprint).is_err());
    assert_eq!(fs::read_to_string(&target.file).unwrap(), old);
    // A file that changed after the person looked at it is not replaced either.
    let reformatted = serde_json::from_str::<Value>(&old).unwrap().to_string();
    fs::write(&target.file, &reformatted).unwrap();
    assert_eq!(
        install(&target, &review.fingerprint).err(),
        Some(HookError::SettingsChanged)
    );
    assert_eq!(fs::read_to_string(&target.file).unwrap(), reformatted);
}
