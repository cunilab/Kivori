//! Two tools with dedicated alert entries, independent of Claude and Codex's shared hook groups.

use super::*;
use crate::ai::providers::{antigravity, opencode};

const ENTRY: &str = "kivori";

fn load_target(target: &Target) -> Result<Loaded, HookError> {
    if target.provider == Provider::Antigravity {
        return load(&target.file);
    }
    // The plugin is a dedicated file. A person's link at this location is never ours.
    if fs::symlink_metadata(&target.file).is_ok_and(|meta| meta.is_symlink()) {
        return Err(HookError::SettingsUnreadable);
    }
    load_raw(&target.file)
}

fn inspect(target: &Target, loaded: &Loaded) -> Result<(HookState, String), HookError> {
    if target.provider == Provider::Antigravity {
        let entry = antigravity::hook_entry(target, cfg!(windows))?;
        let state = match loaded.document.get(ENTRY) {
            None => HookState::NotInstalled,
            Some(old) if *old == entry => HookState::Installed,
            Some(old) if own_entry(old, target) => HookState::Outdated,
            Some(_) => return Err(HookError::SettingsUnreadable),
        };
        return Ok((state, json!({(ENTRY): entry}).to_string()));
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

fn own_entry(value: &Value, target: &Target) -> bool {
    let Some(command) = value["PreInvocation"][0]["command"].as_str() else {
        return false;
    };
    let Some(old) = old_antigravity_target(command, target, cfg!(windows)) else {
        return false;
    };
    antigravity::hook_entry(&old, cfg!(windows)).is_ok_and(|generated| generated == *value)
}

fn old_antigravity_target(command: &str, target: &Target, windows: bool) -> Option<Target> {
    let arguments = format!(" {SUBCOMMAND} antigravity {} ", target.account_id);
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
    let Some(text) = std::str::from_utf8(bytes)
        .ok()
        .and_then(|text| text.strip_prefix(opencode::PLUGIN_HEADER))
        .and_then(|text| text.strip_prefix("// Desktop program: "))
    else {
        return false;
    };
    let Some((program, text)) = text.split_once("\nconst endpointFile = ") else {
        return false;
    };
    let Some((path, _)) = text.split_once(";\n") else {
        return false;
    };
    let Ok(path) = serde_json::from_str::<PathBuf>(path) else {
        return false;
    };
    let Ok(program) = serde_json::from_str::<PathBuf>(program) else {
        return false;
    };
    bytes == opencode::plugin(&target.account_id, &path, &program).as_bytes()
        || bytes == opencode::previous_plugin(&target.account_id, &path, &program).as_bytes()
        || bytes == opencode::legacy_plugin(&target.account_id, &path, &program).as_bytes()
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
            return backup_path(&config.join("kivori-alert-plugin.js"));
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
        document[ENTRY] = antigravity::hook_entry(target, cfg!(windows))?;
        return write(&target.file, &loaded, &document, next.backup.as_deref());
    }
    write_bytes(
        &target.file,
        &loaded,
        next.lines.as_bytes(),
        next.backup.as_deref(),
    )
}

pub(super) fn remove(target: &Target) -> Result<(), HookError> {
    let loaded = load_target(target)?;
    if inspect(target, &loaded)?.0 == HookState::NotInstalled {
        return Ok(());
    }
    let backup = saved_copy(target, &loaded);
    if target.provider == Provider::Antigravity {
        let mut document = loaded.document.clone();
        document
            .as_object_mut()
            .ok_or(HookError::SettingsUnreadable)?
            .shift_remove(ENTRY);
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
        program: dir.path().join("old Kivori's program"),
        endpoint: dir.path().join("endpoint.json"),
        version: None,
    };
    install(&target, &preview(&target).unwrap().fingerprint).unwrap();
    target.program = dir.path().join("new Kivori");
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
        program: dir.path().join("Kivori"),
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
fn a_plugin_updates_and_removes_only_the_file_kivori_wrote() {
    let dir = tempfile::tempdir().unwrap();
    let mut target = Target {
        provider: Provider::OpenCode,
        account_id: "0123456789abcdef".into(),
        file: tool(Provider::OpenCode).hook_file(dir.path()),
        program: dir.path().join("old Kivori"),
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
    target.program = dir.path().join("new Kivori");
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
