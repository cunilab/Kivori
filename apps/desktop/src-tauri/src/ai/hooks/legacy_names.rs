//! Alert lines, the OpenCode plugin and Copilot's hooks file written under the app's earlier name, and their carry-over.

use super::*;
use crate::ai::providers::copilot;

/// The forwarder's earlier subcommand. Lines that still run it are ours.
pub const SUBCOMMAND: &str = "kivori-agent-hook";
pub(super) const EMPTY_GROUP: &str = "kivoriEmptyGroup";
/// The earlier name of the Antigravity entry.
pub(super) const ENTRY: &str = "kivori";
const PLUGIN_FOLDER: &str = "kivori";
/// The earlier name of Copilot's hooks file.
const COPILOT_FILE: &str = "kivori.json";

/// A plugin as the earlier name wrote it: the same text with its own words.
pub(super) fn old_plugin(current: &str) -> String {
    current
        .replace("Managed by Solmarin.", "Managed by Kivori.")
        .replace("Closing Solmarin ", "Closing Kivori ")
        .replace("id: \"solmarin\"", "id: \"kivori\"")
        .replace("SOLMARIN_USAGE_READ", "KIVORI_USAGE_READ")
}

/// The same plugin path with the folder `name`, when `file` is `plugins/<some name>/index.js`.
fn sibling_plugin(file: &Path, name: &str) -> Option<PathBuf> {
    Some(file.parent()?.parent()?.join(name).join(file.file_name()?))
}

fn under_old_name(file: &Path) -> bool {
    file.parent()
        .and_then(Path::file_name)
        .is_some_and(|folder| folder == PLUGIN_FOLDER)
}

/// What carrying one account's alerts over did.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Carried {
    pub changed: bool,
    /// The OpenCode plugin's new place, when it moved.
    pub plugin: Option<PathBuf>,
}

/// Renews what the earlier name wrote for `target`'s account, in place, without a second copy.
///
/// A line whose program still exists and is not this one is left alone: the earlier app is still
/// installed and uses it.
pub fn carry_over(target: &Target) -> Result<Carried, HookError> {
    match target.provider {
        Provider::Antigravity => carry_entry(target),
        Provider::OpenCode => carry_plugin(target),
        Provider::Copilot => carry_file(target),
        Provider::Claude | Provider::Codex => carry_lines(target),
    }
}

fn replaceable(program: &Path, target: &Target) -> bool {
    program == target.program || !program.exists()
}

fn carry_lines(target: &Target) -> Result<Carried, HookError> {
    let loaded = load(&target.file)?;
    let mut next = loaded.document.clone();
    if !renew_lines(&mut next, target) {
        return Ok(Carried::default());
    }
    let backup = backup_path(&loaded.path);
    write(&target.file, &loaded, &next, Some(&backup))?;
    Ok(Carried {
        changed: true,
        plugin: None,
    })
}

fn old_line(line: &Value, target: &Target) -> bool {
    own_handler(line, target.provider).is_some_and(|(program, ..)| {
        line.to_string().contains(SUBCOMMAND) && replaceable(Path::new(&program), target)
    })
}

fn renew_lines(document: &mut Value, target: &Target) -> bool {
    let Some(hooks) = document.get_mut("hooks").and_then(Value::as_object_mut) else {
        return false;
    };
    let mut changed = false;
    for (event, groups) in hooks.iter_mut() {
        let Some(groups) = groups.as_array_mut() else {
            continue;
        };
        for at in (0..groups.len()).rev() {
            let matcher = groups[at]["matcher"].as_str().map(str::to_owned);
            let Some(spec) = tool(target.provider)
                .hooks()
                .iter()
                .find(|spec| spec.event == event && spec.matcher == matcher.as_deref())
            else {
                continue;
            };
            let line = handler(target, spec);
            // The current line may be there already: then the old one only goes.
            let present = groups.iter().any(|group| {
                group["matcher"].as_str() == spec.matcher
                    && group["hooks"]
                        .as_array()
                        .is_some_and(|lines| lines.contains(&line))
            });
            let Some(lines) = groups[at]["hooks"].as_array_mut() else {
                continue;
            };
            let Some(first) = lines.iter().position(|old| old_line(old, target)) else {
                continue;
            };
            changed = true;
            if present {
                lines.retain(|old| !old_line(old, target));
            } else {
                lines[first] = line;
            }
            if lines.is_empty() {
                // Codex finds its lines by position, so the place stays.
                if target.provider == Provider::Codex {
                    groups[at] = empty_place();
                } else {
                    groups.remove(at);
                }
            }
        }
        for group in groups.iter_mut() {
            if let Some(fields) = group.as_object_mut() {
                if let Some(value) = fields.remove(EMPTY_GROUP) {
                    fields.insert(super::EMPTY_GROUP.to_owned(), value);
                }
            }
        }
    }
    changed
}

/// Whether `document` holds an Antigravity entry under the earlier name that the app wrote.
pub(super) fn has_old_entry(document: &Value, target: &Target) -> bool {
    document
        .get(ENTRY)
        .is_some_and(|value| special::own_entry(value, target, SUBCOMMAND))
}

fn carry_entry(target: &Target) -> Result<Carried, HookError> {
    let loaded = load(&target.file)?;
    let replaced = loaded.document.get(ENTRY).is_some_and(|value| {
        has_old_entry(&loaded.document, target)
            && special::entry_program(value, target, SUBCOMMAND)
                .is_some_and(|program| replaceable(&program, target))
    });
    if !replaced {
        return Ok(Carried::default());
    }
    let mut next = loaded.document.clone();
    let fields = next.as_object_mut().ok_or(HookError::SettingsUnreadable)?;
    fields.shift_remove(ENTRY);
    if !fields.contains_key(special::ENTRY) {
        fields.insert(
            special::ENTRY.to_owned(),
            crate::ai::providers::antigravity::hook_entry(target, cfg!(windows))?,
        );
    }
    let backup = backup_path(&loaded.path);
    write(&target.file, &loaded, &next, Some(&backup))?;
    Ok(Carried {
        changed: true,
        plugin: None,
    })
}

/// Where the earlier name's plugin would lie, and where the current one belongs.
fn plugin_places(target: &Target) -> Option<(PathBuf, PathBuf)> {
    if under_old_name(&target.file) {
        Some((
            target.file.clone(),
            sibling_plugin(&target.file, special::ENTRY)?,
        ))
    } else {
        Some((
            sibling_plugin(&target.file, PLUGIN_FOLDER)?,
            target.file.clone(),
        ))
    }
}

/// The plugin the earlier name wrote beside `target`'s, when this app takes its place.
fn replaced_plugin(target: &Target) -> Option<Target> {
    let old = Target {
        file: plugin_places(target)?.0,
        ..target.clone()
    };
    fs::read(&old.file)
        .is_ok_and(|bytes| {
            special::plugin_program(&bytes, &old)
                .is_some_and(|program| replaceable(&program, target))
        })
        .then_some(old)
}

/// Takes away a plugin the earlier name wrote beside `target`'s, keeping a copy.
pub(super) fn remove_old_plugin(target: &Target) -> Result<bool, HookError> {
    let Some(old) = replaced_plugin(target) else {
        return Ok(false);
    };
    special::remove_one(&old)?;
    if let Some(folder) = old.file.parent() {
        // Only when nothing else is in it.
        let _ = fs::remove_dir(folder);
    }
    Ok(true)
}

fn carry_plugin(target: &Target) -> Result<Carried, HookError> {
    let Some((_, place)) = plugin_places(target) else {
        return Ok(Carried::default());
    };
    if replaced_plugin(target).is_none() {
        return Ok(Carried::default());
    }
    let new = Target {
        file: place.clone(),
        ..target.clone()
    };
    if special::state(&new)? != HookState::Installed {
        let review = special::preview(&new)?;
        special::install(&new, &review.fingerprint)?;
    }
    // The old one goes last: when the new one cannot be written, the next start finds the old one
    // and tries again. Until then it reports nothing, because its program is gone.
    remove_old_plugin(target)?;
    Ok(Carried {
        changed: true,
        plugin: Some(place),
    })
}

/// The program a Copilot hooks file runs, when it is exactly what the earlier name wrote for this
/// account.
pub(super) fn old_file_program(document: &Value, target: &Target) -> Option<PathBuf> {
    let line = &document["hooks"]["Stop"][0];
    let old = Target {
        program: line["exec"].as_str()?.into(),
        endpoint: line["args"][3].as_str()?.into(),
        ..target.clone()
    };
    let mut written = copilot::hook_document(&old).ok()?;
    for lines in written["hooks"].as_object_mut()?.values_mut() {
        lines[0]["args"][0] = SUBCOMMAND.into();
    }
    (written == *document).then_some(old.program)
}

/// The hooks file the earlier name wrote beside `target`'s, and the program it runs.
fn old_file(target: &Target) -> Option<(Target, PathBuf)> {
    let old = Target {
        file: target.file.with_file_name(COPILOT_FILE),
        ..target.clone()
    };
    let program = old_file_program(&special::load_target(&old).ok()?.document, &old)?;
    Some((old, program))
}

pub(super) fn has_old_file(target: &Target) -> bool {
    old_file(target).is_some()
}

/// Takes away a hooks file the earlier name wrote beside `target`'s, keeping a copy.
pub(super) fn remove_old_file(target: &Target) -> Result<(), HookError> {
    match old_file(target) {
        Some((old, _)) => special::remove_one(&old),
        None => Ok(()),
    }
}

fn carry_file(target: &Target) -> Result<Carried, HookError> {
    if !old_file(target).is_some_and(|(_, program)| replaceable(&program, target)) {
        return Ok(Carried::default());
    }
    if special::state(target)? == HookState::Installed {
        remove_old_file(target)?;
    } else {
        // Writing the current file takes the old one away, and only once it is written.
        let review = special::preview(target)?;
        special::install(target, &review.fingerprint)?;
    }
    Ok(Carried {
        changed: true,
        plugin: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai::discovery::Around;
    use crate::ai::providers::opencode;
    use crate::ai::service::{AiService, Places};

    fn target(provider: &str, dir: &Path, file: &str) -> Target {
        Target {
            provider: Provider::from_token(provider).unwrap(),
            account_id: "0123456789abcdef".into(),
            file: dir.join(file),
            program: dir.join("Solmarin/solmarin-desktop.exe"),
            endpoint: dir.join("id.cunilab.solmarin/ai-endpoint.json"),
            version: None,
        }
    }

    /// The target as the earlier app had it: its own program and data folder.
    fn earlier(target: &Target, dir: &Path) -> Target {
        Target {
            program: dir.join("Kivori/kivori-desktop.exe"),
            endpoint: dir.join("id.cunilab.kivori/ai-endpoint.json"),
            ..target.clone()
        }
    }

    /// Turns the lines just written into what the earlier name wrote.
    fn make_old(file: &Path) {
        let text = fs::read_to_string(file)
            .unwrap()
            .replace(super::super::SUBCOMMAND, SUBCOMMAND)
            .replace(super::super::EMPTY_GROUP, EMPTY_GROUP)
            .replace(
                &format!("\"{}\":", special::ENTRY),
                &format!("\"{ENTRY}\":"),
            );
        fs::write(file, old_plugin(&text)).unwrap();
    }

    fn installed_old(target: &Target, dir: &Path) {
        let old = earlier(target, dir);
        let review = preview(&old).unwrap();
        install(&old, &review.fingerprint).unwrap();
        make_old(&old.file);
    }

    fn text(file: &Path) -> String {
        fs::read_to_string(file).unwrap()
    }

    #[test]
    fn old_lines_become_one_current_set_and_a_strangers_line_stays() {
        for (provider, file) in [
            ("claude", "settings.json"),
            ("codex", "hooks.json"),
            ("antigravity", "hooks.json"),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let target = target(provider, dir.path(), file);
            let theirs = if provider == "antigravity" {
                r#"{"personal":{"PreInvocation":[{"command":"echo mine"}]}}"#
            } else {
                r#"{"hooks":{"Stop":[{"hooks":[{"type":"command","command":"echo mine","timeout":1}]}]}}"#
            };
            fs::write(&target.file, theirs).unwrap();
            installed_old(&target, dir.path());
            assert_eq!(state(&target), HookState::Outdated, "{provider}");

            assert!(carry_over(&target).unwrap().changed, "{provider}");
            assert_eq!(state(&target), HookState::Installed, "{provider}");
            let renewed = text(&target.file);
            assert!(!renewed.contains("kivori"), "{provider}: {renewed}");
            assert!(renewed.contains("echo mine"), "{provider}");

            assert_eq!(
                carry_over(&target).unwrap(),
                Carried::default(),
                "{provider}"
            );
            assert_eq!(text(&target.file), renewed, "{provider}");

            remove(&target).unwrap();
            let left = text(&target.file);
            assert!(!left.contains("agent-hook"), "{provider}: {left}");
            assert!(left.contains("echo mine"), "{provider}");
        }
    }

    #[test]
    fn old_lines_are_removable_without_renewing_them_first() {
        for (provider, file) in [("claude", "settings.json"), ("antigravity", "hooks.json")] {
            let dir = tempfile::tempdir().unwrap();
            let target = target(provider, dir.path(), file);
            fs::write(&target.file, "{}").unwrap();
            installed_old(&target, dir.path());
            remove(&target).unwrap();
            assert!(!text(&target.file).contains("agent-hook"), "{provider}");
        }
    }

    #[test]
    fn an_old_line_for_an_event_no_longer_used_shows_as_outdated() {
        let dir = tempfile::tempdir().unwrap();
        let target = target("claude", dir.path(), "settings.json");
        fs::write(&target.file, "{}").unwrap();
        installed_old(&target, dir.path());
        let mut document: Value = serde_json::from_str(&text(&target.file)).unwrap();
        let unused = document["hooks"]["Stop"].clone();
        document["hooks"]["NoLongerUsed"] = unused;
        fs::write(&target.file, document.to_string()).unwrap();

        assert!(carry_over(&target).unwrap().changed);
        assert_eq!(state(&target), HookState::Outdated);
        // Renewing by hand takes it out.
        let review = preview(&target).unwrap();
        install(&target, &review.fingerprint).unwrap();
        assert_eq!(state(&target), HookState::Installed);
        assert!(!text(&target.file).contains("kivori"));
    }

    #[test]
    fn lines_of_a_still_installed_earlier_app_are_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        let target = target("claude", dir.path(), "settings.json");
        fs::write(&target.file, "{}").unwrap();
        installed_old(&target, dir.path());
        let old_program = earlier(&target, dir.path()).program;
        fs::create_dir_all(old_program.parent().unwrap()).unwrap();
        fs::write(old_program, b"app").unwrap();
        let before = text(&target.file);
        assert_eq!(carry_over(&target).unwrap(), Carried::default());
        assert_eq!(text(&target.file), before);
    }

    fn copilot(dir: &Path) -> (Target, PathBuf) {
        let target = target("copilot", dir, "hooks/solmarin.json");
        (target, dir.join("hooks/kivori.json"))
    }

    /// The hooks file as the earlier app wrote it for `target`'s account.
    fn installed_old_file(target: &Target, dir: &Path, file: &Path) -> String {
        let old = Target {
            file: file.to_path_buf(),
            ..earlier(target, dir)
        };
        let review = preview(&old).unwrap();
        install(&old, &review.fingerprint).unwrap();
        make_old(&old.file);
        text(file)
    }

    /// Every file in Copilot's hooks folder that Copilot would load.
    fn loaded_by_copilot(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(dir.join("hooks"))
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|name| name.ends_with(".json"))
            .collect();
        names.sort();
        names
    }

    /// The copy kept when the file was taken away.
    fn first_copy(file: &Path) -> PathBuf {
        file.with_file_name("kivori.json.solmarin-backup")
    }

    const PERSONAL: &str = "{\"version\":1,\n\t\"hooks\": {\"preToolUse\": []}}\n";

    #[test]
    fn the_old_copilot_file_becomes_the_current_one_once() {
        let dir = tempfile::tempdir().unwrap();
        let (target, old) = copilot(dir.path());
        fs::create_dir_all(dir.path().join("hooks")).unwrap();
        let personal = dir.path().join("hooks/personal.json");
        fs::write(&personal, PERSONAL).unwrap();
        let written = installed_old_file(&target, dir.path(), &old);
        assert!(written.contains("kivori-agent-hook"), "{written}");
        assert_eq!(state(&target), HookState::Outdated);

        assert!(carry_over(&target).unwrap().changed);
        assert_eq!(state(&target), HookState::Installed);
        assert_eq!(
            loaded_by_copilot(dir.path()),
            ["personal.json", "solmarin.json"]
        );
        assert!(!text(&target.file).contains("kivori"));
        assert_eq!(text(&first_copy(&old)), written);
        assert_eq!(text(&personal), PERSONAL);

        let renewed = text(&target.file);
        assert_eq!(carry_over(&target).unwrap(), Carried::default());
        assert_eq!(text(&target.file), renewed);

        remove(&target).unwrap();
        assert_eq!(loaded_by_copilot(dir.path()), ["personal.json"]);
        assert_eq!(text(&personal), PERSONAL);
    }

    #[test]
    fn the_old_copilot_file_of_a_still_installed_earlier_app_waits_for_the_person() {
        let dir = tempfile::tempdir().unwrap();
        let (target, old) = copilot(dir.path());
        let written = installed_old_file(&target, dir.path(), &old);
        let old_program = earlier(&target, dir.path()).program;
        fs::create_dir_all(old_program.parent().unwrap()).unwrap();
        fs::write(old_program, b"app").unwrap();

        assert_eq!(carry_over(&target).unwrap(), Carried::default());
        assert_eq!(text(&old), written);
        assert!(!target.file.exists());
        assert_eq!(state(&target), HookState::Outdated);

        // "Update alerts" takes the old lines over, as it does for the other tools.
        let review = preview(&target).unwrap();
        install(&target, &review.fingerprint).unwrap();
        assert_eq!(state(&target), HookState::Installed);
        assert!(!old.exists());
        assert_eq!(text(&first_copy(&old)), written);
    }

    #[test]
    fn the_old_copilot_file_is_removable_without_renewing_it_first() {
        let dir = tempfile::tempdir().unwrap();
        let (target, old) = copilot(dir.path());
        let written = installed_old_file(&target, dir.path(), &old);
        remove(&target).unwrap();
        assert!(loaded_by_copilot(dir.path()).is_empty());
        assert_eq!(text(&first_copy(&old)), written);
        assert_eq!(state(&target), HookState::NotInstalled);
    }

    /// A build without Copilot set the account aside. Its alert file is still the earlier app's.
    #[test]
    fn a_set_aside_account_is_back_before_the_old_alert_lines_are_looked_at() {
        for earlier_installed in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let places = Places {
                home: dir.path().join("home"),
                data: Some(dir.path().join("id.cunilab.solmarin")),
                program: dir.path().join("Solmarin/solmarin-desktop.exe"),
                around: Around::default(),
            };
            let data = places.data.clone().unwrap();
            let (mut target, old) = copilot(&places.home.join(".copilot"));
            target.program.clone_from(&places.program);
            target.endpoint = data.join("ai-endpoint.json");
            let written = installed_old_file(&target, dir.path(), &old);
            if earlier_installed {
                let program = earlier(&target, dir.path()).program;
                fs::create_dir_all(program.parent().unwrap()).unwrap();
                fs::write(program, b"app").unwrap();
            }
            let aside = serde_json::json!({"version": 1, "accounts": [], "unknown": [
                {"list": "accounts", "entry": {
                    "id": target.account_id, "provider": "copilot", "name": "Copilot",
                    "folder": null, "usageEnabled": true, "alertsEnabled": true,
                    "usageBilled": false, "found": true, "alertsAsked": true,
                }},
            ]});
            fs::create_dir_all(&data).unwrap();
            fs::write(data.join("ai-accounts-extra.json"), aside.to_string()).unwrap();

            let service = AiService::start(places, Box::new(|_| {}));
            service.shutdown();
            assert_eq!(service.snapshot().accounts[0].id, target.account_id);
            if earlier_installed {
                assert_eq!(text(&old), written);
                // "Update alerts" is offered, and does this.
                assert_eq!(state(&target), HookState::Outdated);
                let review = preview(&target).unwrap();
                install(&target, &review.fingerprint).unwrap();
            }
            assert_eq!(state(&target), HookState::Installed, "{earlier_installed}");
            assert!(!old.exists());
        }
    }

    #[test]
    fn a_left_over_old_copilot_file_goes_at_the_next_start() {
        let dir = tempfile::tempdir().unwrap();
        let (target, old) = copilot(dir.path());
        let written = installed_old_file(&target, dir.path(), &old);
        // Cut off between writing the current file and taking the old one away.
        fs::write(&old, "in the way").unwrap();
        let review = preview(&target).unwrap();
        install(&target, &review.fingerprint).unwrap();
        fs::write(&old, &written).unwrap();

        assert!(carry_over(&target).unwrap().changed);
        assert_eq!(loaded_by_copilot(dir.path()), ["solmarin.json"]);
    }

    #[test]
    fn an_old_copilot_file_the_app_did_not_write_like_this_is_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        let (target, old) = copilot(dir.path());
        let written = installed_old_file(&target, dir.path(), &old);
        let mut with_theirs: Value = serde_json::from_str(&written).unwrap();
        with_theirs["hooks"]["preToolUse"] = serde_json::json!([{"type": "command"}]);
        for theirs in [
            "not json".to_string(),
            with_theirs.to_string(),
            // Another account's file, and one that runs something else.
            written.replace("0123456789abcdef", "fedcba9876543210"),
            written.replace("kivori-agent-hook", "their-hook"),
        ] {
            fs::write(&old, &theirs).unwrap();
            assert_eq!(state(&target), HookState::NotInstalled, "{theirs}");
            assert_eq!(carry_over(&target).unwrap(), Carried::default(), "{theirs}");
            let review = preview(&target).unwrap();
            install(&target, &review.fingerprint).unwrap();
            remove(&target).unwrap();
            assert_eq!(text(&old), theirs);
            assert!(!target.file.exists());
        }
    }

    #[test]
    fn the_old_copilot_file_stays_until_the_new_one_can_be_written() {
        let dir = tempfile::tempdir().unwrap();
        let (target, old) = copilot(dir.path());
        let written = installed_old_file(&target, dir.path(), &old);
        fs::write(&target.file, "theirs").unwrap();

        assert!(carry_over(&target).is_err());
        assert_eq!(text(&old), written);
        assert_eq!(text(&target.file), "theirs");

        fs::remove_file(&target.file).unwrap();
        assert!(carry_over(&target).unwrap().changed);
        assert!(!old.exists());
        assert_eq!(state(&target), HookState::Installed);
    }

    #[test]
    fn the_opencode_plugin_moves_to_the_new_folder_once() {
        for saved_old_path in [true, false] {
            let dir = tempfile::tempdir().unwrap();
            let old_file = dir.path().join("plugins/kivori/index.js");
            let new_file = dir.path().join("plugins/solmarin/index.js");
            let mut target = target("opencode", dir.path(), "plugins/solmarin/index.js");
            let old = earlier(&target, dir.path());
            fs::create_dir_all(old_file.parent().unwrap()).unwrap();
            let plugin = old_plugin(&opencode::plugin(
                &old.account_id,
                &old.endpoint,
                &old.program,
            ));
            fs::write(&old_file, &plugin).unwrap();
            if saved_old_path {
                target.file = old_file.clone();
            }

            let carried = carry_over(&target).unwrap();
            assert_eq!(carried.plugin.as_deref(), Some(new_file.as_path()));
            assert!(!old_file.exists());
            assert!(text(&new_file).contains("Managed by Solmarin."));

            target.file = new_file.clone();
            assert_eq!(carry_over(&target).unwrap(), Carried::default());
            remove(&target).unwrap();
            assert!(!new_file.exists() && !old_file.exists());
        }
    }

    #[test]
    fn the_old_plugin_stays_until_the_new_one_can_be_written() {
        let dir = tempfile::tempdir().unwrap();
        let old_file = dir.path().join("plugins/kivori/index.js");
        let new_file = dir.path().join("plugins/solmarin/index.js");
        let target = target("opencode", dir.path(), "plugins/solmarin/index.js");
        let old = earlier(&target, dir.path());
        let plugin = old_plugin(&opencode::plugin(
            &old.account_id,
            &old.endpoint,
            &old.program,
        ));
        fs::create_dir_all(old_file.parent().unwrap()).unwrap();
        fs::create_dir_all(new_file.parent().unwrap()).unwrap();
        fs::write(&old_file, &plugin).unwrap();
        fs::write(&new_file, "export default {}").unwrap();

        assert!(carry_over(&target).is_err());
        assert_eq!(text(&old_file), plugin);
        assert_eq!(text(&new_file), "export default {}");

        // Once the other file is gone the next start finishes.
        fs::remove_file(&new_file).unwrap();
        assert!(carry_over(&target).unwrap().changed);
        assert!(!old_file.exists());
        assert!(text(&new_file).contains("Managed by Solmarin."));
    }

    #[test]
    fn a_strangers_file_in_the_old_plugin_folder_is_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        let old_file = dir.path().join("plugins/kivori/index.js");
        fs::create_dir_all(old_file.parent().unwrap()).unwrap();
        fs::write(&old_file, "export default {}").unwrap();
        let target = target("opencode", dir.path(), "plugins/solmarin/index.js");
        assert_eq!(carry_over(&target).unwrap(), Carried::default());
        assert_eq!(text(&old_file), "export default {}");
    }
}
