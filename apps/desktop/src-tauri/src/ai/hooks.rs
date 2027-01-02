//! Adding and removing Solmarin's hook lines in a tool's settings file, or its own alert file.
//!
//! Only Solmarin's own entries are ever touched: everything else, the status line included, is kept in
//! its order. Every write keeps a copy of the file beside it with the same access rights, because a
//! settings file can hold secrets. Those contents never leave this module.

use std::collections::HashMap;
use std::fs;
use std::hash::{Hash, Hasher};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde::de::{self, MapAccess, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer};
use serde_json::{json, Map, Value};

use super::model::{HookState, Provider};
use super::providers::{tool, HookSpec, Version};

pub mod legacy_names;
mod special;

/// The forwarder's subcommand.
pub const SUBCOMMAND: &str = "solmarin-agent-hook";
const MAX_BYTES: u64 = 4 * 1024 * 1024;
const BOM: &[u8] = b"\xef\xbb\xbf";
const EMPTY_GROUP: &str = "solmarinEmptyGroup";

/// Where one account's lines go and what they run.
#[derive(Debug, Clone)]
pub struct Target {
    pub provider: Provider,
    pub account_id: String,
    /// The settings file.
    pub file: PathBuf,
    /// Solmarin's own program.
    pub program: PathBuf,
    /// The file that tells the forwarder where Solmarin listens.
    pub endpoint: PathBuf,
    /// The installed tool's version, if it is known.
    pub version: Option<Version>,
}

impl Target {
    /// Whether this tool's line is added. An older tool warns about an event it does not have at
    /// every start, so a newer event is left out while the version is not known, unless the line
    /// says to keep it.
    fn knows(&self, spec: &HookSpec) -> bool {
        spec.since.is_none_or(|since| {
            self.version
                .map_or(spec.kept_when_unknown, |version| version >= since)
        })
    }
}

/// What installing would do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Preview {
    pub file: PathBuf,
    /// `None` when there is no file to back up or nothing will be written.
    pub backup: Option<PathBuf>,
    /// Only the lines being added.
    pub lines: String,
    /// Changes if the file does.
    pub fingerprint: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HookError {
    SettingsChanged,
    SettingsUnreadable,
    SharedMatcher(PathBuf),
    SharedPosition(PathBuf),
    /// The settings file is a link to a file that is not there.
    SettingsLinkBroken,
    /// Writing failed and the old file could not be put back. `backup` has its contents and `file`
    /// is the settings file itself, behind any link.
    NotRestored {
        file: PathBuf,
        backup: PathBuf,
    },
    /// The file displaced by a successful replacement was not the one reviewed.
    ReplacedNewer {
        file: PathBuf,
        backup: PathBuf,
    },
    #[cfg(windows)]
    BackupElsewhere {
        file: PathBuf,
        backup: PathBuf,
    },
    Failed,
}

impl HookError {
    pub(super) fn backup_elsewhere(&self) -> bool {
        #[cfg(windows)]
        {
            matches!(self, Self::BackupElsewhere { .. })
        }
        #[cfg(not(windows))]
        {
            false
        }
    }

    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::SettingsChanged => "settingsChanged",
            Self::SettingsUnreadable => "settingsUnreadable",
            Self::SharedMatcher(_) => "settingsSharedMatcher",
            Self::SharedPosition(_) => "settingsSharedPosition",
            Self::SettingsLinkBroken => "settingsLinkBroken",
            Self::NotRestored { .. } => "settingsNotRestored",
            Self::ReplacedNewer { .. } => "settingsReplacedNewer",
            #[cfg(windows)]
            Self::BackupElsewhere { .. } => "settingsBackupElsewhere",
            Self::Failed => "failed",
        }
    }

    /// What the webview is told: the code, followed when the person needs them by the paths of the
    /// copy and of the settings file, each on a line of its own.
    #[must_use]
    pub fn report(&self) -> String {
        match self {
            Self::NotRestored { file, backup } | Self::ReplacedNewer { file, backup } => {
                format!("{}:{}\n{}", self.code(), backup.display(), file.display())
            }
            #[cfg(windows)]
            Self::BackupElsewhere { file, backup } => {
                format!("{}:{}\n{}", self.code(), backup.display(), file.display())
            }
            Self::SharedMatcher(file) | Self::SharedPosition(file) => {
                format!("{}:{}", self.code(), file.display())
            }
            other => other.code().to_string(),
        }
    }
}

/// Quotes a PowerShell literal. PowerShell treats the curly single quotes as quotes too.
fn powershell_quote(text: &str) -> String {
    let mut quoted = String::from("'");
    for c in text.chars() {
        if matches!(c, '\'' | '\u{2018}' | '\u{2019}' | '\u{201a}' | '\u{201b}') {
            quoted.push(c);
        }
        quoted.push(c);
    }
    quoted.push('\'');
    quoted
}

pub(super) fn sh_quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', "'\\''"))
}

/// A shell line that runs the forwarder only while Solmarin is still installed, and succeeds either
/// way, so a moved or removed Solmarin is never an error inside the agent.
fn guard(target: &Target) -> String {
    let program = target.program.to_string_lossy();
    let endpoint = target.endpoint.to_string_lossy();
    let (provider, account) = (target.provider.token(), &target.account_id);
    if cfg!(windows) {
        let program = powershell_quote(&program);
        let endpoint = powershell_quote(&endpoint);
        // `Out-Null` makes PowerShell wait for a program without a console window.
        format!(
            "if (Test-Path -LiteralPath {program} -PathType Leaf) \
             {{ & {program} {SUBCOMMAND} {provider} {account} {endpoint} | Out-Null }}; exit 0"
        )
    } else {
        let program = sh_quote(&program);
        let endpoint = sh_quote(&endpoint);
        format!(
            "if [ -x {program} ]; then {program} {SUBCOMMAND} {provider} {account} {endpoint} \
             >/dev/null 2>&1; fi; exit 0"
        )
    }
}

/// One hook handler, in the form each tool runs it.
fn handler(target: &Target, spec: &HookSpec) -> Value {
    let guard = guard(target);
    let mut handler = match target.provider {
        // A program and its arguments, so no further shell reads the line.
        Provider::Claude if cfg!(windows) => json!({
            "type": "command",
            "command": "powershell.exe",
            "args": ["-NoProfile", "-NonInteractive", "-Command", guard],
        }),
        Provider::Claude => json!({"type": "command", "command": "/bin/sh", "args": ["-c", guard]}),
        // Codex takes one line: PowerShell runs it on Windows, the person's shell elsewhere.
        Provider::Codex if cfg!(windows) => json!({"type": "command", "command": guard}),
        Provider::Codex => json!({
            "type": "command",
            "command": format!("/bin/sh -c {}", sh_quote(&guard)),
        }),
        Provider::Antigravity | Provider::OpenCode | Provider::Copilot => {
            unreachable!("separate alert format")
        }
    };
    if spec.background {
        handler["async"] = Value::Bool(true);
    }
    handler["timeout"] = spec.timeout_s.into();
    handler
}

/// Solmarin's group for one event.
fn group(target: &Target, spec: &HookSpec) -> Value {
    let mut group = Map::new();
    if let Some(matcher) = spec.matcher {
        group.insert("matcher".to_string(), matcher.into());
    }
    group.insert("hooks".to_string(), json!([handler(target, spec)]));
    Value::Object(group)
}

/// Reads exactly one literal in the quoting form used by `guard` and `handler`.
fn unquote(text: &str) -> Option<(String, &str)> {
    let mut rest = text.strip_prefix('\'')?;
    let mut value = String::new();
    loop {
        let at = rest.find(|c| {
            c == '\''
                || (cfg!(windows) && matches!(c, '\u{2018}' | '\u{2019}' | '\u{201a}' | '\u{201b}'))
        })?;
        value.push_str(&rest[..at]);
        rest = &rest[at..];
        if cfg!(windows) {
            let quote = rest.chars().next()?;
            rest = &rest[quote.len_utf8()..];
            if let Some(after) = rest.strip_prefix(quote) {
                value.push(quote);
                rest = after;
            } else {
                return (quote == '\'').then_some((value, rest));
            }
        } else if let Some(after) = rest.strip_prefix("'\\''") {
            value.push('\'');
            rest = after;
        } else {
            return Some((value, &rest[1..]));
        }
    }
}

fn own_guard(text: &str, provider: Provider) -> Option<(String, &str, String)> {
    let (prefix, middle, suffix) = if cfg!(windows) {
        (
            "if (Test-Path -LiteralPath ",
            " -PathType Leaf) { & ",
            " | Out-Null }; exit 0",
        )
    } else {
        ("if [ -x ", " ]; then ", " >/dev/null 2>&1; fi; exit 0")
    };
    let (program, rest) = unquote(text.strip_prefix(prefix)?)?;
    let (invoked, rest) = unquote(rest.strip_prefix(middle)?)?;
    let rest = rest
        .strip_prefix(' ')?
        .strip_prefix(SUBCOMMAND)
        .or_else(|| {
            rest.strip_prefix(' ')?
                .strip_prefix(legacy_names::SUBCOMMAND)
        })?
        .strip_prefix(' ')?;
    let rest = rest.strip_prefix(provider.token())?.strip_prefix(' ')?;
    let (account, endpoint) = rest.split_once(' ')?;
    let (endpoint, rest) = unquote(endpoint)?;
    (!program.is_empty()
        && program == invoked
        && super::store::valid_id(account)
        && !endpoint.is_empty()
        && rest == suffix)
        .then_some((program, account, endpoint))
}

fn is_ours(handler: &Value, provider: Provider) -> bool {
    own_handler(handler, provider).is_some()
}

fn own_handler(handler: &Value, provider: Provider) -> Option<(String, String, String)> {
    let fields = handler.as_object()?;
    if handler["type"] != "command"
        || !handler["timeout"].is_u64()
        || fields.get("async").is_some_and(|value| !value.is_boolean())
        || fields.keys().any(|key| {
            !matches!(
                key.as_str(),
                "type" | "command" | "timeout" | "async" | "args"
            )
        })
    {
        return None;
    }
    let command = handler["command"].as_str()?;
    let decoded;
    let guard = match provider {
        Provider::Claude => {
            let args = handler["args"].as_array()?;
            match (cfg!(windows), command, args.as_slice()) {
                (true, "powershell.exe", [profile, interactive, option, guard])
                    if profile == "-NoProfile"
                        && interactive == "-NonInteractive"
                        && option == "-Command" =>
                {
                    guard.as_str()
                }
                (false, "/bin/sh", [option, guard]) if option == "-c" => guard.as_str(),
                _ => None,
            }
        }
        Provider::Codex if fields.contains_key("args") => None,
        Provider::Codex if cfg!(windows) => Some(command),
        Provider::Codex => {
            decoded = command.strip_prefix("/bin/sh -c ").and_then(unquote);
            decoded
                .as_ref()
                .and_then(|(value, rest)| rest.is_empty().then_some(value.as_str()))
        }
        Provider::Antigravity | Provider::OpenCode | Provider::Copilot => None,
    };
    let (program, account, endpoint) = own_guard(guard?, provider)?;
    Some((program, account.to_string(), endpoint))
}

/// Every one of Solmarin's handlers in the document, as `(event, group holding just it)`.
fn installed(document: &Value, provider: Provider) -> Vec<(String, Value)> {
    let mut found = Vec::new();
    let Some(hooks) = document["hooks"].as_object() else {
        return found;
    };
    for (event, groups) in hooks {
        for group in groups.as_array().into_iter().flatten() {
            let Some(handlers) = group["hooks"].as_array() else {
                continue;
            };
            for handler in handlers {
                if is_ours(handler, provider) {
                    let mut single = group.clone();
                    // Extra fields can belong to the other handlers in a shared Codex group.
                    // The approval still compares the original group in full.
                    if provider == Provider::Codex && handlers.len() > 1 {
                        if let Some(fields) = single.as_object_mut() {
                            fields.retain(|key, _| matches!(key.as_str(), "hooks" | "matcher"));
                        }
                    }
                    single["hooks"] = json!([handler]);
                    found.push((event.clone(), single));
                }
            }
        }
    }
    found
}

fn empty_place() -> Value {
    json!({"hooks": [], (EMPTY_GROUP): true})
}

fn is_empty_place(group: &Value) -> bool {
    group.as_object().is_some_and(|fields| {
        fields.len() == 2
            && (group[EMPTY_GROUP] == true || group[legacy_names::EMPTY_GROUP] == true)
            && group["hooks"].as_array().is_some_and(Vec::is_empty)
    })
}

fn trim_empty_places(groups: &mut Vec<Value>) -> bool {
    let before = groups.len();
    while groups.last().is_some_and(is_empty_place) {
        groups.pop();
    }
    groups.len() != before
}

/// Takes Solmarin's handlers out. Codex keys trust by group index, so only trailing empty places go.
fn strip(document: &mut Value, provider: Provider) {
    let Some(root) = document.as_object_mut() else {
        return;
    };
    let Some(hooks) = root.get_mut("hooks").and_then(Value::as_object_mut) else {
        return;
    };
    let mut removed = false;
    let mut empty_events = Vec::new();
    for (event, groups) in hooks.iter_mut() {
        let Some(groups) = groups.as_array_mut() else {
            continue;
        };
        let mut touched = false;
        groups.retain_mut(|group| {
            let Some(handlers) = group.get_mut("hooks").and_then(Value::as_array_mut) else {
                return true;
            };
            let before = handlers.len();
            handlers.retain(|handler| !is_ours(handler, provider));
            let changed = handlers.len() != before;
            touched |= changed;
            if !changed || !handlers.is_empty() {
                return true;
            }
            if provider == Provider::Codex {
                *group = empty_place();
                return true;
            }
            false
        });
        if provider == Provider::Codex {
            touched |= trim_empty_places(groups);
        }
        removed |= touched;
        if touched && groups.is_empty() {
            empty_events.push(event.clone());
        }
    }
    for event in empty_events {
        hooks.shift_remove(&event);
    }
    if removed && hooks.is_empty() {
        root.shift_remove("hooks");
    }
}

/// Where Solmarin's own group stands among each event's groups.
fn places(document: &Value, provider: Provider) -> HashMap<String, usize> {
    let ours = |group: &Value| {
        group["hooks"].as_array().is_some_and(|handlers| {
            !handlers.is_empty() && handlers.iter().all(|h| is_ours(h, provider))
        })
    };
    document["hooks"]
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(event, groups)| {
            let at = groups.as_array()?.iter().position(ours)?;
            Some((event.clone(), at))
        })
        .collect()
}

/// Puts the current lines in the place of Solmarin's earlier ones. A tool may remember a line by its
/// place among an event's lines, so no other line moves.
fn renew(document: &mut Value, target: &Target, file: &Path) -> Result<(), HookError> {
    if target.provider == Provider::Codex {
        return renew_codex(document, target, file);
    }
    let places = places(document, target.provider);
    strip(document, target.provider);
    add(document, target, &places)
}

fn renew_codex(document: &mut Value, target: &Target, file: &Path) -> Result<(), HookError> {
    let hooks = hooks_mut(document)?;
    let specs = tool(target.provider)
        .hooks()
        .iter()
        .filter(|spec| target.knows(spec));
    for spec in specs.clone() {
        event_groups(hooks, spec.event)?;
    }
    let mut emptied = Vec::new();
    for (event, groups) in hooks.iter_mut() {
        let Some(groups) = groups.as_array_mut() else {
            continue;
        };
        let wanted = specs
            .clone()
            .find(|spec| spec.event == event)
            .map(|spec| group(target, spec));
        let mut found = false;
        for existing in groups.iter_mut() {
            let Some(handlers) = existing["hooks"].as_array() else {
                continue;
            };
            let mut keep = None;
            let mut surplus = None;
            let mut shared = false;
            for (at, line) in handlers.iter().enumerate() {
                if is_ours(line, Provider::Codex) {
                    if !found && wanted.is_some() {
                        keep = Some(at);
                        found = true;
                    } else {
                        surplus.get_or_insert(at);
                    }
                } else {
                    shared = true;
                    if surplus.is_some() {
                        return Err(HookError::SharedPosition(file.to_path_buf()));
                    }
                }
            }
            if let (Some(at), Some(wanted)) = (keep, &wanted) {
                if !shared {
                    *existing = wanted.clone();
                    continue;
                }
                if existing.get("matcher") != wanted.get("matcher") {
                    return Err(HookError::SharedMatcher(file.to_path_buf()));
                }
                existing["hooks"][at] = wanted["hooks"][0].clone();
            }
            if surplus == Some(0) {
                *existing = empty_place();
            } else if let Some((at, handlers)) = surplus.zip(existing["hooks"].as_array_mut()) {
                handlers.truncate(at);
            }
        }
        let trimmed = trim_empty_places(groups);
        if let Some(wanted) = wanted.filter(|_| !found) {
            if let Some(place) = groups.iter_mut().find(|group| is_empty_place(group)) {
                *place = wanted;
            } else {
                groups.push(wanted);
            }
        } else if trimmed && groups.is_empty() {
            emptied.push(event.clone());
        }
    }
    for event in emptied {
        hooks.shift_remove(&event);
    }
    Ok(())
}

fn hooks_mut(document: &mut Value) -> Result<&mut Map<String, Value>, HookError> {
    document
        .as_object_mut()
        .ok_or(HookError::SettingsUnreadable)?
        .entry("hooks")
        .or_insert_with(|| Value::Object(Map::new()))
        .as_object_mut()
        .ok_or(HookError::SettingsUnreadable)
}

fn event_groups<'a>(
    hooks: &'a mut Map<String, Value>,
    event: &str,
) -> Result<&'a mut Vec<Value>, HookError> {
    hooks
        .entry(event)
        .or_insert_with(|| Value::Array(Vec::new()))
        .as_array_mut()
        .ok_or(HookError::SettingsUnreadable)
}

/// Adds Solmarin's lines, each at its place in `places`, or else last.
fn add(
    document: &mut Value,
    target: &Target,
    places: &HashMap<String, usize>,
) -> Result<(), HookError> {
    let hooks = hooks_mut(document)?;
    for spec in tool(target.provider).hooks() {
        if !target.knows(spec) {
            continue;
        }
        let groups = event_groups(hooks, spec.event)?;
        let at = places.get(spec.event).copied().unwrap_or(groups.len());
        groups.insert(at.min(groups.len()), group(target, spec));
    }
    Ok(())
}

#[derive(PartialEq, Eq)]
#[cfg_attr(test, derive(Debug))]
pub struct Approval {
    pub path: PathBuf,
    pub lines: Vec<ApprovedLine>,
}

#[derive(PartialEq, Eq)]
#[cfg_attr(test, derive(Debug))]
pub struct ApprovedLine {
    pub event: &'static str,
    pub group_index: usize,
    pub handler_index: usize,
    pub command: String,
    pub matcher: Option<&'static str>,
    pub timeout_s: u32,
    pub background: bool,
    /// The whole group is compared again before trusting a handler. Its other settings stay here.
    group: Value,
}

fn approved(document: &Value, path: PathBuf, target: &Target) -> Option<Approval> {
    if target.provider != Provider::Codex || state_in(document, target) != HookState::Installed {
        return None;
    }
    let lines = tool(target.provider)
        .hooks()
        .iter()
        .filter(|spec| target.knows(spec))
        .map(|spec| {
            let expected = handler(target, spec);
            let (group_index, handler_index, group) = document["hooks"][spec.event]
                .as_array()?
                .iter()
                .enumerate()
                .find_map(|(at, group)| {
                    let index = group["hooks"]
                        .as_array()?
                        .iter()
                        .position(|line| line == &expected)?;
                    Some((at, index, group))
                })?;
            Some(ApprovedLine {
                event: spec.event,
                group_index,
                handler_index,
                command: expected["command"].as_str()?.to_string(),
                matcher: spec.matcher,
                timeout_s: spec.timeout_s,
                background: spec.background,
                group: group.clone(),
            })
        })
        .collect::<Option<Vec<_>>>()?;
    Some(Approval { path, lines })
}

/// Reads the complete current Solmarin lines and the positions Codex uses for trust.
pub fn approval(target: &Target) -> Option<Approval> {
    if target.provider.own_alert_entry() {
        return None;
    }
    let loaded = load(&target.file).ok()?;
    approved(&loaded.document, loaded.path, target)
}

struct Loaded {
    /// The file itself, with links resolved, so a linked settings file stays linked.
    path: PathBuf,
    /// `None` when there is no file.
    bytes: Option<Vec<u8>>,
    document: Value,
}

/// The path behind the links: of the file, or else of the nearest folder above it that exists.
fn resolve(file: &Path) -> PathBuf {
    for existing in file.ancestors() {
        let (Ok(real), Ok(rest)) = (fs::canonicalize(existing), file.strip_prefix(existing)) else {
            continue;
        };
        let real = plain(real);
        // Joining nothing would add a separator.
        return if rest.as_os_str().is_empty() {
            real
        } else {
            real.join(rest)
        };
    }
    file.to_path_buf()
}

fn load_raw(file: &Path) -> Result<Loaded, HookError> {
    let path = resolve(file);
    let meta = match fs::metadata(&path) {
        Ok(meta) => meta,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            // Writing here would put a plain file in the place of the person's link.
            if fs::symlink_metadata(&path).is_ok() {
                return Err(HookError::SettingsLinkBroken);
            }
            return Ok(Loaded {
                path,
                bytes: None,
                document: Value::Object(Map::new()),
            });
        }
        Err(_) => return Err(HookError::SettingsUnreadable),
    };
    if !meta.is_file() || meta.len() > MAX_BYTES {
        return Err(HookError::SettingsUnreadable);
    }
    let bytes = read_bytes(&path).map_err(|_| HookError::SettingsUnreadable)?;
    Ok(Loaded {
        path,
        bytes: Some(bytes),
        document: Value::Null,
    })
}

#[cfg(test)]
#[test]
fn duplicate_keys_anywhere_make_settings_unreadable() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("hooks.json");
    for bytes in [
        r#"{"hooks": {}, "hooks": {}}"#,
        r#"{"other": [{"name": "one", "\u006eame": "two"}]}"#,
    ] {
        fs::write(&path, bytes).unwrap();
        assert!(matches!(load(&path), Err(HookError::SettingsUnreadable)));
        assert_eq!(fs::read_to_string(&path).unwrap(), bytes);
    }
}

fn load(file: &Path) -> Result<Loaded, HookError> {
    let mut loaded = load_raw(file)?;
    let Some(bytes) = loaded.bytes.as_deref() else {
        return Ok(loaded);
    };
    let text = bytes.strip_prefix(BOM).unwrap_or(bytes);
    let document = if text.iter().all(u8::is_ascii_whitespace) {
        Value::Object(Map::new())
    } else {
        serde_json::from_slice::<UniqueKeys>(text)
            .map_err(|_| HookError::SettingsUnreadable)?
            .0
    };
    if !document.is_object() || !matches!(document["hooks"], Value::Null | Value::Object(_)) {
        return Err(HookError::SettingsUnreadable);
    }
    loaded.document = document;
    Ok(loaded)
}

/// Keep JSON's original value types and member order, but refuse ambiguous objects.
struct UniqueKeys(Value);

enum JsonKey {
    Member(String),
    Number,
}

impl<'de> Deserialize<'de> for JsonKey {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Key;
        impl<'de> Visitor<'de> for Key {
            type Value = JsonKey;

            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("a JSON member name")
            }

            fn visit_some<D: Deserializer<'de>>(self, member: D) -> Result<Self::Value, D::Error> {
                String::deserialize(member).map(JsonKey::Member)
            }

            fn visit_borrowed_str<E: de::Error>(self, _: &'de str) -> Result<Self::Value, E> {
                Ok(JsonKey::Number)
            }
        }
        // serde_json visits actual object keys as Some. Its exact-number adapter instead
        // supplies a borrowed string directly, even when an object uses that same key text.
        deserializer.deserialize_option(Key)
    }
}

impl<'de> Deserialize<'de> for UniqueKeys {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Json;
        impl<'de> Visitor<'de> for Json {
            type Value = UniqueKeys;

            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("JSON with unique object keys")
            }

            fn visit_bool<E: de::Error>(self, value: bool) -> Result<Self::Value, E> {
                Ok(UniqueKeys(value.into()))
            }

            fn visit_i64<E: de::Error>(self, value: i64) -> Result<Self::Value, E> {
                Ok(UniqueKeys(value.into()))
            }

            fn visit_u64<E: de::Error>(self, value: u64) -> Result<Self::Value, E> {
                Ok(UniqueKeys(value.into()))
            }

            fn visit_f64<E: de::Error>(self, value: f64) -> Result<Self::Value, E> {
                Ok(UniqueKeys(value.into()))
            }

            fn visit_str<E: de::Error>(self, value: &str) -> Result<Self::Value, E> {
                Ok(UniqueKeys(value.into()))
            }

            fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
                Ok(UniqueKeys(Value::Null))
            }

            fn visit_seq<A: SeqAccess<'de>>(self, mut values: A) -> Result<Self::Value, A::Error> {
                let mut array = Vec::new();
                while let Some(UniqueKeys(value)) = values.next_element()? {
                    array.push(value);
                }
                Ok(UniqueKeys(Value::Array(array)))
            }

            fn visit_map<A: MapAccess<'de>>(self, mut values: A) -> Result<Self::Value, A::Error> {
                let mut object = Map::new();
                while let Some(key) = values.next_key()? {
                    let JsonKey::Member(key) = key else {
                        let number: serde_json::Number = values
                            .next_value::<String>()?
                            .parse()
                            .map_err(de::Error::custom)?;
                        return Ok(UniqueKeys(Value::Number(number)));
                    };
                    let UniqueKeys(value) = values.next_value()?;
                    if object.insert(key, value).is_some() {
                        return Err(de::Error::custom("duplicate JSON key"));
                    }
                }
                Ok(UniqueKeys(Value::Object(object)))
            }
        }
        deserializer.deserialize_any(Json)
    }
}

fn read_bytes(file: &Path) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    fs::File::open(file)?
        .take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(io::Error::other("settings file is too large"));
    }
    Ok(bytes)
}

/// Drops the `\\?\` prefix `canonicalize` adds on Windows, which only clutters what is shown.
pub(super) fn plain(path: PathBuf) -> PathBuf {
    match path.to_str().and_then(|text| text.strip_prefix(r"\\?\")) {
        Some(rest) if !rest.starts_with("UNC\\") => PathBuf::from(rest),
        _ => path,
    }
}

/// The first free name for a copy of `path`.
fn backup_path(path: &Path) -> PathBuf {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let mut candidate = path.with_file_name(format!("{name}.solmarin-backup"));
    let mut n = 1u32;
    while fs::symlink_metadata(&candidate).is_ok() {
        n += 1;
        candidate = path.with_file_name(format!("{name}.solmarin-backup-{n}"));
    }
    candidate
}

#[must_use]
pub fn state(target: &Target) -> HookState {
    if target.provider.own_alert_entry() {
        return special::state(target).unwrap_or(HookState::Unreadable);
    }
    let Ok(loaded) = load(&target.file) else {
        return HookState::Unreadable;
    };
    state_in(&loaded.document, target)
}

pub(super) fn owns_opencode_plugin(target: &Target) -> Option<bool> {
    special::owns_plugin(target)
}

pub fn supports_question_alerts(target: &Target) -> bool {
    tool(target.provider)
        .hooks()
        .iter()
        .any(|spec| spec.event == "PreToolUse" && target.knows(spec))
}

pub fn question_version_unknown(target: &Target) -> bool {
    target.version.is_none()
        && tool(target.provider)
            .hooks()
            .iter()
            .any(|spec| spec.event == "PreToolUse" && !target.knows(spec))
}

fn state_in(document: &Value, target: &Target) -> HookState {
    let mut found = installed(document, target.provider);
    if found.is_empty() {
        return HookState::NotInstalled;
    }
    for spec in tool(target.provider).hooks() {
        let group = group(target, spec);
        // With the version unknown, lines are right with and without a newer event.
        let unsure = spec.since.is_some() && target.version.is_none();
        match found
            .iter()
            .position(|(e, g)| e == spec.event && *g == group)
        {
            Some(at) if unsure || target.knows(spec) => {
                found.swap_remove(at);
            }
            None if unsure || !target.knows(spec) => {}
            _ => return HookState::Outdated,
        }
    }
    if found.is_empty() {
        HookState::Installed
    } else {
        HookState::Outdated
    }
}

fn fingerprint(loaded: &Loaded, lines: &str, backup: Option<&Path>) -> String {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    loaded.path.hash(&mut hasher);
    loaded.bytes.hash(&mut hasher);
    lines.hash(&mut hasher);
    backup.hash(&mut hasher);
    format!("{:016x}", hasher.finish())
}

fn lines(target: &Target) -> Result<String, HookError> {
    let mut document = json!({});
    add(&mut document, target, &HashMap::new())?;
    serde_json::to_string_pretty(&document).map_err(|_| HookError::Failed)
}

pub fn preview(target: &Target) -> Result<Preview, HookError> {
    if target.provider.own_alert_entry() {
        return special::preview(target);
    }
    let loaded = load(&target.file)?;
    let lines = lines(target)?;
    let mut next = loaded.document.clone();
    if state_in(&loaded.document, target) != HookState::Installed {
        // Fail now, not after the person agreed, if the lines cannot be added.
        renew(&mut next, target, &loaded.path)?;
    }
    let writes = next != loaded.document;
    let backup = (writes && loaded.bytes.is_some()).then(|| backup_path(&loaded.path));
    let fingerprint = fingerprint(&loaded, &lines, backup.as_deref());
    Ok(Preview {
        backup,
        fingerprint,
        file: loaded.path,
        lines: if writes { lines } else { String::new() },
    })
}

/// Adds the lines the person saw. Doing it again changes nothing.
pub fn install(target: &Target, seen: &str) -> Result<Option<Approval>, HookError> {
    if target.provider.own_alert_entry() {
        special::install(target, seen)?;
        return Ok(None);
    }
    let loaded = load(&target.file)?;
    let installed = state_in(&loaded.document, target) == HookState::Installed;
    if installed && target.provider != Provider::Codex {
        return Ok(None);
    }
    let backup = (!installed && loaded.bytes.is_some()).then(|| backup_path(&loaded.path));
    if fingerprint(&loaded, &lines(target)?, backup.as_deref()) != seen {
        return Err(HookError::SettingsChanged);
    }
    if installed {
        return Ok(approved(&loaded.document, loaded.path, target));
    }
    let mut next = loaded.document.clone();
    renew(&mut next, target, &loaded.path)?;
    if next != loaded.document {
        write(&target.file, &loaded, &next, backup.as_deref())?;
    }
    Ok(approved(&next, loaded.path, target))
}

/// Removes Solmarin's lines and nothing else.
pub fn remove(target: &Target) -> Result<(), HookError> {
    if target.provider.own_alert_entry() {
        return special::remove(target);
    }
    let loaded = load(&target.file)?;
    if target.provider == Provider::Codex && removal_moves_handler(&loaded.document) {
        return Err(HookError::SharedPosition(loaded.path));
    }
    if installed(&loaded.document, target.provider).is_empty() {
        return Ok(());
    }
    let mut next = loaded.document.clone();
    strip(&mut next, target.provider);
    let backup = backup_path(&loaded.path);
    write(&target.file, &loaded, &next, Some(&backup))
}

#[cfg(test)]
#[test]
fn antigravity_keeps_the_persons_named_hooks_and_backs_up_before_install() {
    let dir = tempfile::tempdir().unwrap();
    let target = Target {
        provider: Provider::from_token("antigravity").expect("Antigravity is supported"),
        account_id: "0123456789abcdef".into(),
        file: dir.path().join("hooks.json"),
        program: dir.path().join("Solmarin desktop"),
        endpoint: dir.path().join("endpoint.json"),
        version: None,
    };
    let original = br#"{"personal":{"PreInvocation":[{"command":"echo custom"}]}}"#;
    fs::write(&target.file, original).unwrap();
    let review = preview(&target).unwrap();
    install(&target, &review.fingerprint).unwrap();
    assert_eq!(fs::read(review.backup.unwrap()).unwrap(), original);
    let after: Value = serde_json::from_slice(&fs::read(&target.file).unwrap()).unwrap();
    assert_eq!(
        after["solmarin"]["PreToolUse"][0]["matcher"],
        "ask_question"
    );
    remove(&target).unwrap();
    let after: Value = serde_json::from_slice(&fs::read(&target.file).unwrap()).unwrap();
    assert_eq!(after, serde_json::from_slice::<Value>(original).unwrap());
}

/// Codex stores the person's trust and off switch at the handler's existing index.
fn removal_moves_handler(document: &Value) -> bool {
    document["hooks"]
        .as_object()
        .into_iter()
        .flat_map(Map::values)
        .flat_map(|groups| groups.as_array().into_iter().flatten())
        .any(|group| {
            let mut ours_seen = false;
            group["hooks"]
                .as_array()
                .into_iter()
                .flatten()
                .any(|handler| {
                    if is_ours(handler, Provider::Codex) {
                        ours_seen = true;
                        return false;
                    }
                    ours_seen
                })
        })
}

/// Writes `document` in the place of the file that was read from `file`. Nothing is written when
/// another program has changed that file since.
fn write(
    file: &Path,
    loaded: &Loaded,
    document: &Value,
    backup: Option<&Path>,
) -> Result<(), HookError> {
    let mut bytes = serde_json::to_vec_pretty(document).map_err(|_| HookError::Failed)?;
    let original = loaded.bytes.as_deref();
    if original.is_none_or(|old| old.ends_with(b"\n")) {
        bytes.push(b'\n');
    }
    if original.is_some_and(|old| old.starts_with(BOM)) {
        bytes.splice(0..0, BOM.iter().copied());
    }
    write_bytes(file, loaded, &bytes, backup)
}

#[cfg(test)]
thread_local! {
    pub(super) static FAIL_SETTINGS_STAGE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    #[cfg(windows)]
    pub(super) static BLOCK_BACKUP_PUBLICATION: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn write_bytes(
    file: &Path,
    loaded: &Loaded,
    bytes: &[u8],
    backup: Option<&Path>,
) -> Result<(), HookError> {
    #[cfg(test)]
    if FAIL_SETTINGS_STAGE.with(|fail| fail.replace(false)) {
        return Err(HookError::Failed);
    }
    let tmp = stage(&loaded.path, bytes).map_err(|_| HookError::Failed)?;
    // Writing the new file took a while. Check the original file and the reviewed copy path.
    let taken = backup.is_some_and(|path| {
        !matches!(fs::symlink_metadata(path), Err(error) if error.kind() == io::ErrorKind::NotFound)
    });
    let result = if taken || !unchanged(file, loaded) {
        Err(HookError::SettingsChanged)
    } else {
        put(loaded, &tmp, backup)
    };
    // Already gone after a success.
    let _ = fs::remove_file(&tmp);
    result
}

/// Creates a file only the person can read, and only if there is none.
fn create_private(path: &Path) -> io::Result<fs::File> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path)
}

/// Writes `bytes` to a new file beside `path`, under a name nothing else has, and returns that
/// name. The caller alone removes the file again.
fn stage(path: &Path, bytes: &[u8]) -> io::Result<PathBuf> {
    static STAGED: AtomicU64 = AtomicU64::new(0);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let (tmp, mut file) = loop {
        let n = STAGED.fetch_add(1, Ordering::Relaxed);
        let tmp = path.with_file_name(format!("{name}.solmarin-new-{}-{n}", std::process::id()));
        match create_private(&tmp) {
            Ok(file) => break (tmp, file),
            // Somebody else's, perhaps left by an earlier run.
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
    };
    match file.write_all(bytes).and_then(|()| file.sync_all()) {
        Ok(()) => Ok(tmp),
        Err(error) => {
            let _ = fs::remove_file(&tmp);
            Err(error)
        }
    }
}

/// Whether the file is still the one that was read: the same path behind its links, the same bytes.
fn unchanged(file: &Path, loaded: &Loaded) -> bool {
    load_raw(file).is_ok_and(|now| now.path == loaded.path && now.bytes == loaded.bytes)
}

/// Moves the staged file into place.
fn put(loaded: &Loaded, tmp: &Path, backup: Option<&Path>) -> Result<(), HookError> {
    match backup {
        Some(backup) => replace_with_reviewed_backup(
            &loaded.path,
            tmp,
            backup,
            loaded.bytes.as_deref().ok_or(HookError::Failed)?,
        ),
        None => place_new(tmp, &loaded.path).map_err(|error| match error.kind() {
            io::ErrorKind::AlreadyExists => HookError::SettingsChanged,
            _ => HookError::Failed,
        }),
    }
}

#[cfg(unix)]
fn replace_with_reviewed_backup(
    target: &Path,
    new: &Path,
    backup: &Path,
    old: &[u8],
) -> Result<(), HookError> {
    replace_or_restore(target, new, backup, old, replace_keeping_backup)
}

#[cfg(test)]
#[test]
fn replacing_settings_cannot_overwrite_a_backup_claimed_by_another_writer() {
    let root = tempfile::tempdir().unwrap();
    let live = root.path().join("hooks.json");
    let staged = root.path().join("new");
    let backup = root.path().join("hooks.json.solmarin-backup");
    fs::write(&live, "original").unwrap();
    fs::write(&staged, "updated").unwrap();
    fs::write(&backup, "other writer's backup").unwrap();
    let error = replace_with_reviewed_backup(&live, &staged, &backup, b"original").unwrap_err();
    assert_eq!(
        fs::read_to_string(&backup).unwrap(),
        "other writer's backup"
    );
    #[cfg(windows)]
    {
        let HookError::BackupElsewhere { backup, .. } = error else {
            panic!("the original backup must be recoverable: {error:?}");
        };
        assert_eq!(fs::read_to_string(backup).unwrap(), "original");
    }
    #[cfg(unix)]
    assert_eq!(error, HookError::Failed);
}

#[cfg(windows)]
fn replace_with_reviewed_backup(
    target: &Path,
    new: &Path,
    backup: &Path,
    old: &[u8],
) -> Result<(), HookError> {
    // ReplaceFileW can overwrite its backup argument. Give it a path in a directory this
    // writer created exclusively, then publish the backup without replacing another file.
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let directory = loop {
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let directory = backup.with_extension(format!("solmarin-copy-{}-{n}", std::process::id()));
        match fs::create_dir(&directory) {
            Ok(()) => break directory,
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(_) => return Err(HookError::Failed),
        }
    };
    let held = directory.join("settings.backup");
    let result = replace_or_restore(target, new, &held, old, replace_keeping_backup);
    let result = result.and_then(|()| {
        #[cfg(test)]
        if BLOCK_BACKUP_PUBLICATION.with(|block| block.replace(false)) {
            fs::create_dir(backup).unwrap();
        }
        place_new(&held, backup).map_err(|_| HookError::BackupElsewhere {
            file: target.to_path_buf(),
            backup: held,
        })
    });
    let _ = fs::remove_dir(directory);
    result
}

/// Moves `source` to `target` only if nothing is there: a file that appeared meanwhile is never
/// replaced.
fn place_new(source: &Path, target: &Path) -> io::Result<()> {
    match fs::hard_link(source, target) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => return Err(error),
        // Some disks have no hard links.
        Err(_) => copy_new(source, target)?,
    }
    // The file is in place; a second name left behind does no harm.
    let _ = fs::remove_file(source);
    Ok(())
}

/// Copies `source` into a file that this call creates, with the same access rights.
fn copy_new(source: &Path, target: &Path) -> io::Result<()> {
    copy_new_by(source, target, |file, bytes| file.write_all(bytes))
}

fn copy_new_by(
    source: &Path,
    target: &Path,
    write: impl FnOnce(&mut fs::File, &[u8]) -> io::Result<()>,
) -> io::Result<()> {
    let bytes = fs::read(source)?;
    let permissions = fs::metadata(source)?.permissions();
    let mut file = create_private(target)?;
    write(&mut file, &bytes)
        .and_then(|()| file.set_permissions(permissions))
        .and_then(|()| file.sync_all())
        .inspect_err(|_| {
            // Another program may have saved its own file here meanwhile: that one stays.
            if fs::read(target).is_ok_and(|found| bytes.starts_with(&found)) {
                let _ = fs::remove_file(target);
            }
        })
}

/// Runs `replace`. It can fail when the old file is left only as its copy, for example on Windows
/// with `ERROR_UNABLE_TO_MOVE_REPLACEMENT_2`. The old file is then put back, without replacing
/// anything that appeared meanwhile.
fn replace_or_restore(
    target: &Path,
    new: &Path,
    backup: &Path,
    old: &[u8],
    replace: impl Fn(&Path, &Path, &Path) -> io::Result<()>,
) -> Result<(), HookError> {
    let Err(error) = replace(target, new, backup) else {
        return if read_bytes(backup).is_ok_and(|bytes| bytes == old) {
            Ok(())
        } else {
            Err(HookError::ReplacedNewer {
                file: target.to_path_buf(),
                backup: backup.to_path_buf(),
            })
        };
    };
    tracing::warn!(%error, "a settings file could not be replaced");
    if matches!(target.try_exists(), Ok(false)) {
        let _ = place_new(backup, target);
    }
    // Still, or again, where it was.
    let back = fs::read(target).is_ok_and(|bytes| bytes == old);
    Err(if !back && backup.is_file() {
        HookError::NotRestored {
            file: target.to_path_buf(),
            backup: backup.to_path_buf(),
        }
    } else {
        HookError::Failed
    })
}

/// Puts `new` in place of `target` and keeps the old file as `backup`, both with its access rights.
#[cfg(windows)]
fn replace_keeping_backup(target: &Path, new: &Path, backup: &Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::Storage::FileSystem::{ReplaceFileW, REPLACE_FILE_FLAGS};

    let wide = |path: &Path| -> Vec<u16> { path.as_os_str().encode_wide().chain([0]).collect() };
    let (target, new, backup) = (wide(target), wide(new), wide(backup));
    // SAFETY: the three names are NUL-terminated and outlive the call.
    unsafe {
        ReplaceFileW(
            PCWSTR(target.as_ptr()),
            PCWSTR(new.as_ptr()),
            PCWSTR(backup.as_ptr()),
            REPLACE_FILE_FLAGS(0),
            None,
            None,
        )
    }
    .map_err(io::Error::other)
}

#[cfg(unix)]
fn replace_keeping_backup(target: &Path, new: &Path, backup: &Path) -> io::Result<()> {
    replace_keeping_backup_by(
        target,
        new,
        backup,
        |from, to| fs::hard_link(from, to),
        |from, to| fs::rename(from, to),
    )
}

#[cfg(unix)]
fn replace_keeping_backup_by(
    target: &Path,
    new: &Path,
    backup: &Path,
    link: impl FnOnce(&Path, &Path) -> io::Result<()>,
    publish: impl FnOnce(&Path, &Path) -> io::Result<()>,
) -> io::Result<()> {
    use std::os::unix::fs::MetadataExt;

    let original = fs::symlink_metadata(target)?;
    if !original.is_file() {
        return Err(io::Error::other(
            "the live settings path is no longer a file",
        ));
    }
    let copied = match link(target, backup) {
        Ok(()) => false,
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => return Err(error),
        // Some filesystems lack hard links. The live path stays in place during the copy.
        Err(_) => {
            copy_new(target, backup)?;
            true
        }
    };
    let saved = fs::symlink_metadata(backup)?;
    fs::set_permissions(new, saved.permissions())?;
    let live = fs::symlink_metadata(target)?;
    let same_file = |a: &fs::Metadata, b: &fs::Metadata| a.dev() == b.dev() && a.ino() == b.ino();
    let matches = live.is_file()
        && saved.is_file()
        && if copied {
            same_file(&original, &live) && read_bytes(backup)? == read_bytes(target)?
        } else {
            same_file(&saved, &live)
        };
    if !matches {
        return Err(io::Error::other(
            "the live settings file no longer matches its backup",
        ));
    }
    // Another program can still rename a new file over the live path between this check and ours.
    publish(new, target)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECRET: &str = "sk-secret-in-env-block";

    fn existing() -> String {
        format!(
            r#"{{
  "statusLine": {{ "type": "command", "command": "my-status" }},
  "env": {{ "TOKEN": "{SECRET}" }},
  "hooks": {{
    "Stop": [ {{ "hooks": [ {{ "type": "command", "command": "mine-on-stop" }} ] }} ],
    "PreToolUse": [ {{ "matcher": "Bash", "hooks": [ {{ "type": "command", "command": "mine" }} ] }} ]
  }},
  "model": "x"
}}
"#
        )
    }

    fn target(dir: &Path, provider: Provider) -> Target {
        Target {
            provider,
            account_id: "0123456789abcdef".to_string(),
            file: tool(provider).hook_file(dir),
            program: dir.join("solmarin-desktop.exe"),
            endpoint: dir.join("ai-endpoint.json"),
            version: Some(match provider {
                Provider::Claude => (2, 1, 357),
                Provider::Codex => (0, 179, 0),
                Provider::Antigravity => (1, 6, 7),
                Provider::OpenCode => (2, 6, 7),
                Provider::Copilot => (1, 0, 129),
            }),
        }
    }

    fn add_lines(target: &Target) {
        let seen = preview(target).unwrap().fingerprint;
        install(target, &seen).unwrap();
    }

    fn read(path: &Path) -> Value {
        serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
    }

    fn keys(value: &Value) -> Vec<String> {
        value.as_object().unwrap().keys().cloned().collect()
    }

    fn backups(dir: &Path) -> Vec<PathBuf> {
        let mut found: Vec<_> = fs::read_dir(dir)
            .unwrap()
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| path.to_string_lossy().contains(".solmarin-backup"))
            .collect();
        found.sort();
        found
    }

    #[test]
    fn the_question_upgrade_keeps_foreign_groups_and_backs_up_the_previous_lines() {
        for provider in [Provider::Claude, Provider::Codex] {
            let folder = tempfile::tempdir().unwrap();
            let mut target = target(folder.path(), provider);
            if provider == Provider::Codex {
                target.version = Some((0, 180, 0));
            }
            let mut legacy = serde_json::from_str(&existing()).unwrap();
            let old_target = Target {
                program: folder.path().join("previous/solmarin-desktop.exe"),
                ..target.clone()
            };
            add(&mut legacy, &old_target, &HashMap::new()).unwrap();
            legacy["hooks"]["PreToolUse"].as_array_mut().unwrap().pop();
            let old_bytes = serde_json::to_vec_pretty(&legacy).unwrap();
            fs::write(&target.file, &old_bytes).unwrap();
            let shown = preview(&target).unwrap();
            assert!(shown.lines.contains("PreToolUse"));
            assert_eq!(fs::read(&target.file).unwrap(), old_bytes);
            assert!(backups(folder.path()).is_empty());
            install(&target, &shown.fingerprint).unwrap();
            let updated = read(&target.file);
            assert_eq!(
                updated["hooks"]["PreToolUse"][0],
                legacy["hooks"]["PreToolUse"][0]
            );
            assert_eq!(state(&target), HookState::Installed);
            assert_eq!(fs::read(&backups(folder.path())[0]).unwrap(), old_bytes);
            assert!(preview(&target).unwrap().lines.is_empty());
            if provider == Provider::Codex {
                let approval = approval(&target).unwrap();
                let question = approval
                    .lines
                    .iter()
                    .find(|line| line.event == "PreToolUse")
                    .unwrap();
                assert_eq!(question.group_index, 1);
                assert_eq!(
                    question.matcher,
                    Some("^(request_user_input|request_user_input_async)$")
                );
            }
        }
    }

    #[test]
    fn adds_beside_everything_already_there_once_and_takes_only_its_own_back() {
        for provider in [Provider::Claude, Provider::Codex] {
            let dir = tempfile::tempdir().unwrap();
            let target = target(dir.path(), provider);
            let original = existing();
            fs::write(&target.file, &original).unwrap();
            let before: Value = serde_json::from_str(&original).unwrap();
            assert_eq!(state(&target), HookState::NotInstalled);

            let shown = preview(&target).unwrap();
            assert!(!shown.lines.contains(SECRET) && !shown.lines.contains("mine"));
            assert!(shown.lines.contains(SUBCOMMAND));
            install(&target, &shown.fingerprint).unwrap();

            assert_eq!(state(&target), HookState::Installed);
            let after = read(&target.file);
            assert_eq!(keys(&after), keys(&before), "key order is kept");
            for key in ["statusLine", "env", "model"] {
                assert_eq!(after[key], before[key]);
            }
            assert_eq!(
                after["hooks"]["PreToolUse"][0],
                before["hooks"]["PreToolUse"][0]
            );
            assert_eq!(after["hooks"]["Stop"][0], before["hooks"]["Stop"][0]);
            assert_eq!(after["hooks"]["Stop"].as_array().unwrap().len(), 2);
            let backup = shown.backup.unwrap();
            assert_eq!(fs::read_to_string(&backup).unwrap(), original);

            // Codex needs a current preview even for already installed lines, so trust uses the
            // file the person saw. Repeating a current preview changes nothing.
            let installed = fs::read(&target.file).unwrap();
            let repeated = install(&target, &shown.fingerprint);
            if provider == Provider::Codex {
                assert_eq!(repeated, Err(HookError::SettingsChanged));
            } else {
                repeated.unwrap();
            }
            add_lines(&target);
            assert_eq!(fs::read(&target.file).unwrap(), installed);
            assert_eq!(backups(dir.path()).len(), 1);

            remove(&target).unwrap();
            assert_eq!(state(&target), HookState::NotInstalled);
            assert_eq!(read(&target.file), before);
            assert_eq!(keys(&read(&target.file)["hooks"]), keys(&before["hooks"]));
            assert_eq!(backups(dir.path()).len(), 2);
        }
    }

    #[test]
    fn only_complete_solmarin_commands_are_updated_and_removed() {
        for provider in [Provider::Claude, Provider::Codex] {
            let dir = tempfile::tempdir().unwrap();
            let target = target(dir.path(), provider);
            let mut moved = target.clone();
            moved.program = dir.path().join("old 'program’");
            moved.endpoint = dir.path().join("old 'endpoint’");
            moved.account_id = "fedcba9876543210".into();
            let stop = tool(provider)
                .hooks()
                .iter()
                .find(|s| s.event == "Stop")
                .unwrap();
            let mut extended = handler(&moved, stop);
            if let Some(args) = extended["args"].as_array_mut() {
                let guard = args.last_mut().unwrap();
                *guard = format!("{}; echo extra", guard.as_str().unwrap()).into();
            } else {
                extended["command"] =
                    format!("{}; echo extra", extended["command"].as_str().unwrap()).into();
            }
            let foreign = json!({"hooks": [
                {"type": "command", "command": "echo solmarin-agent-hook"},
                {"type": "command", "command": "foreign-script", "args": [SUBCOMMAND]},
                extended
            ]});
            let original = json!({"hooks": {"Stop": [foreign.clone()]}});
            fs::write(&target.file, original.to_string()).unwrap();
            assert_eq!(state(&target), HookState::NotInstalled);
            let old = json!({"hooks": {"Stop": [foreign, group(&moved, stop)]}});
            fs::write(&target.file, old.to_string()).unwrap();
            assert_eq!(state(&target), HookState::Outdated);
            add_lines(&target);
            assert_eq!(
                read(&target.file)["hooks"]["Stop"],
                json!([foreign, group(&target, stop)])
            );
            remove(&target).unwrap();
            assert_eq!(read(&target.file), original);
        }
    }

    #[test]
    fn a_missing_file_is_created_and_emptied_again() {
        let dir = tempfile::tempdir().unwrap();
        let target = target(dir.path(), Provider::Codex);
        let shown = preview(&target).unwrap();
        assert_eq!(shown.backup, None);
        assert!(!target.file.exists(), "a preview writes nothing");
        install(&target, &shown.fingerprint).unwrap();
        assert_eq!(state(&target), HookState::Installed);
        remove(&target).unwrap();
        assert_eq!(read(&target.file), json!({}));
    }

    #[test]
    fn lines_from_an_earlier_place_are_replaced_not_doubled() {
        let dir = tempfile::tempdir().unwrap();
        let mut target = target(dir.path(), Provider::Claude);
        add_lines(&target);
        let count = installed(&read(&target.file), target.provider).len();
        target.program = dir.path().join("moved").join("solmarin-desktop.exe");
        assert_eq!(state(&target), HookState::Outdated);
        add_lines(&target);
        assert_eq!(state(&target), HookState::Installed);
        assert_eq!(installed(&read(&target.file), target.provider).len(), count);
        // A line the person deleted is put back.
        let mut document = read(&target.file);
        document["hooks"]
            .as_object_mut()
            .unwrap()
            .shift_remove("Stop");
        fs::write(&target.file, document.to_string()).unwrap();
        assert_eq!(state(&target), HookState::Outdated);
        add_lines(&target);
        assert_eq!(installed(&read(&target.file), target.provider).len(), count);
    }

    /// A tool may remember a line by its place among an event's lines, Codex among them.
    #[test]
    fn updated_lines_stay_where_they_were_so_no_other_line_moves() {
        let dir = tempfile::tempdir().unwrap();
        let mut target = target(dir.path(), Provider::Codex);
        add_lines(&target);
        let mut document = read(&target.file);
        let theirs = json!({"hooks": [{"type": "command", "command": "echo theirs"}]});
        document["hooks"]["Stop"]
            .as_array_mut()
            .unwrap()
            .push(theirs.clone());
        fs::write(&target.file, document.to_string()).unwrap();
        target.program = dir.path().join("moved").join("solmarin-desktop.exe");
        add_lines(&target);
        assert_eq!(state(&target), HookState::Installed);
        assert_eq!(read(&target.file)["hooks"]["Stop"][1], theirs);
    }

    #[test]
    fn codex_updates_its_handler_in_a_shared_group_at_the_same_index() {
        let dir = tempfile::tempdir().unwrap();
        let mut target = target(dir.path(), Provider::Codex);
        add_lines(&target);
        let mut document = read(&target.file);
        let foreign = json!({"type": "command", "command": "echo theirs"});
        document["hooks"]["Stop"][0]["hooks"]
            .as_array_mut()
            .unwrap()
            .push(foreign.clone());
        document["hooks"]["Stop"]
            .as_array_mut()
            .unwrap()
            .push(json!({"hooks": [foreign.clone()]}));
        fs::write(&target.file, document.to_string()).unwrap();
        target.program = dir.path().join("moved").join("solmarin-desktop.exe");
        add_lines(&target);
        let actual = read(&target.file);
        let spec = tool(target.provider)
            .hooks()
            .iter()
            .find(|s| s.event == "Stop")
            .unwrap();
        assert_eq!(
            actual["hooks"]["Stop"][0]["hooks"],
            json!([handler(&target, spec), foreign])
        );
        assert_eq!(actual["hooks"]["Stop"][1], document["hooks"]["Stop"][1]);
        assert_eq!(state(&target), HookState::Installed);
    }

    #[test]
    fn codex_refuses_a_different_shared_matcher_until_the_other_hook_is_moved() {
        let dir = tempfile::tempdir().unwrap();
        let target = target(dir.path(), Provider::Codex);
        add_lines(&target);
        let mut document = read(&target.file);
        let foreign = json!({"type": "command", "command": "echo theirs"});
        document["hooks"]["Stop"][0]["matcher"] = json!("theirs");
        document["hooks"]["Stop"][0]["hooks"]
            .as_array_mut()
            .unwrap()
            .push(foreign.clone());
        let before = document.to_string();
        fs::write(&target.file, &before).unwrap();
        assert_eq!(
            preview(&target),
            Err(HookError::SharedMatcher(resolve(&target.file)))
        );
        assert_eq!(fs::read_to_string(&target.file).unwrap(), before);
        assert!(backups(dir.path()).is_empty());

        assert_eq!(
            remove(&target),
            Err(HookError::SharedPosition(resolve(&target.file)))
        );
        assert_eq!(fs::read_to_string(&target.file).unwrap(), before);
        assert!(backups(dir.path()).is_empty());
        let theirs = json!({"matcher": "theirs", "hooks": [foreign]});
        document["hooks"]["Stop"][0]["hooks"]
            .as_array_mut()
            .unwrap()
            .pop();
        document["hooks"]["Stop"]
            .as_array_mut()
            .unwrap()
            .push(theirs.clone());
        fs::write(&target.file, document.to_string()).unwrap();
        remove(&target).unwrap();
        assert_eq!(
            read(&target.file)["hooks"]["Stop"],
            json!([empty_place(), theirs])
        );
        add_lines(&target);
        assert_eq!(read(&target.file)["hooks"]["Stop"][1], theirs);
        assert_eq!(state(&target), HookState::Installed);
    }

    #[test]
    fn codex_keeps_its_empty_place_and_reuses_it_without_touching_other_empty_groups() {
        let dir = tempfile::tempdir().unwrap();
        let target = target(dir.path(), Provider::Codex);
        let empty = json!({"hooks": []});
        let foreign = json!({"hooks": [{"type": "command", "command": "echo theirs"}]});
        let initial = json!({"hooks": {"Stop": [empty]}});
        fs::write(&target.file, initial.to_string()).unwrap();
        add_lines(&target);
        let mut document = read(&target.file);
        document["hooks"]["Stop"]
            .as_array_mut()
            .unwrap()
            .push(foreign.clone());
        fs::write(&target.file, document.to_string()).unwrap();
        let installed = document["hooks"]["Stop"].clone();

        for _ in 0..3 {
            remove(&target).unwrap();
            let removed = read(&target.file);
            let groups = removed["hooks"]["Stop"].as_array().unwrap();
            assert_eq!(groups.len(), 3);
            assert_eq!(groups[0], empty);
            assert_eq!(groups[1]["hooks"], json!([]));
            assert_eq!(groups[2], foreign);
            assert_eq!(state(&target), HookState::NotInstalled);
            add_lines(&target);
            assert_eq!(read(&target.file)["hooks"]["Stop"], installed);
        }
    }

    #[test]
    fn codex_update_cleans_old_lines_without_moving_other_groups() {
        let foreign = json!({"hooks": [{"type": "command", "command": "echo theirs"}]});
        for case in [
            "duplicates",
            "unused event",
            "extra fields",
            "shared extra fields",
        ] {
            let dir = tempfile::tempdir().unwrap();
            let target = target(dir.path(), Provider::Codex);
            add_lines(&target);
            let mut document = read(&target.file);
            let original = document["hooks"]["Stop"][0].clone();
            let line = original["hooks"][0].clone();
            let (event, expected, removed) = match case {
                "duplicates" => {
                    let mixed = json!({"hooks": [foreign["hooks"][0], line]});
                    document["hooks"]["Stop"] = json!([original, original, mixed, original]);
                    (
                        "Stop",
                        json!([original, empty_place(), foreign]),
                        json!([empty_place(), empty_place(), foreign]),
                    )
                }
                "unused event" => {
                    document["hooks"]["RetiredEvent"] = json!([original, foreign, original]);
                    (
                        "RetiredEvent",
                        json!([empty_place(), foreign]),
                        json!([empty_place(), foreign]),
                    )
                }
                "extra fields" => {
                    document["hooks"]["Stop"][0]["extra"] = json!(true);
                    ("Stop", json!([original]), Value::Null)
                }
                _ => {
                    let shared = json!({"extra": true, "hooks": [foreign["hooks"][0], line]});
                    document["hooks"]["Stop"][0] = shared.clone();
                    document["hooks"]["Stop"][0]["hooks"][1]["timeout"] = json!(20);
                    (
                        "Stop",
                        json!([shared]),
                        json!([{ "extra": true, "hooks": foreign["hooks"] }]),
                    )
                }
            };
            fs::write(&target.file, document.to_string()).unwrap();
            assert_eq!(state(&target), HookState::Outdated, "{case}");
            let shown = preview(&target).unwrap();
            assert!(!shown.lines.is_empty(), "{case}");
            assert!(
                install(&target, &shown.fingerprint).unwrap().is_some(),
                "{case}"
            );
            assert_eq!(state(&target), HookState::Installed, "{case}");
            assert_eq!(read(&target.file)["hooks"][event], expected, "{case}");
            remove(&target).unwrap();
            assert_eq!(state(&target), HookState::NotInstalled, "{case}");
            assert_eq!(
                read(&target.file)["hooks"]
                    .get(event)
                    .unwrap_or(&Value::Null),
                &removed,
                "{case}"
            );
        }
    }

    #[test]
    fn codex_refuses_to_move_a_foreign_handler_when_cleaning_surplus_lines() {
        let dir = tempfile::tempdir().unwrap();
        let target = target(dir.path(), Provider::Codex);
        add_lines(&target);
        let mut document = read(&target.file);
        let line = document["hooks"]["Stop"][0]["hooks"][0].clone();
        let foreign = json!({"type": "command", "command": "echo theirs"});
        document["hooks"]["Stop"][0]["hooks"] = json!([line, line, foreign]);
        let before = document.to_string();
        fs::write(&target.file, &before).unwrap();
        assert_eq!(
            preview(&target),
            Err(HookError::SharedPosition(resolve(&target.file)))
        );
        assert_eq!(fs::read_to_string(&target.file).unwrap(), before);
        assert!(backups(dir.path()).is_empty());
        assert_eq!(
            remove(&target),
            Err(HookError::SharedPosition(resolve(&target.file)))
        );
        assert_eq!(fs::read_to_string(&target.file).unwrap(), before);
        assert!(backups(dir.path()).is_empty());
    }

    #[test]
    fn only_codex_refuses_removal_that_would_shift_a_shared_handler() {
        for (provider, event, foreign_first) in [
            (Provider::Codex, "RetiredEvent", false),
            (Provider::Codex, "Stop", true),
            (Provider::Claude, "Stop", false),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let target = target(dir.path(), provider);
            let spec = tool(provider)
                .hooks()
                .iter()
                .find(|spec| spec.event == "Stop")
                .unwrap();
            let own = handler(&target, spec);
            let foreign = json!({"type": "command", "command": "echo theirs"});
            let lines = if foreign_first {
                json!([foreign, own])
            } else {
                json!([own, foreign])
            };
            let before = json!({"hooks": {(event): [{"hooks": lines}]}}).to_string();
            fs::write(&target.file, &before).unwrap();
            if provider == Provider::Codex && !foreign_first {
                assert_eq!(
                    remove(&target),
                    Err(HookError::SharedPosition(resolve(&target.file)))
                );
                assert_eq!(fs::read_to_string(&target.file).unwrap(), before);
                assert!(backups(dir.path()).is_empty());
            } else {
                remove(&target).unwrap();
                assert_eq!(
                    read(&target.file)["hooks"][event][0]["hooks"],
                    json!([foreign])
                );
            }
        }
    }

    #[test]
    fn a_file_it_cannot_understand_is_left_alone() {
        for broken in [
            "{ // comment\n}",
            "[1]",
            r#"{"hooks": []}"#,
            r#"{"hooks":{"Stop":{}}}"#,
        ] {
            let dir = tempfile::tempdir().unwrap();
            let target = target(dir.path(), Provider::Claude);
            fs::write(&target.file, broken).unwrap();
            assert_eq!(
                preview(&target),
                Err(HookError::SettingsUnreadable),
                "{broken}"
            );
            assert!(install(&target, "0").is_err());
            let _ = remove(&target);
            assert_eq!(fs::read_to_string(&target.file).unwrap(), broken);
            assert!(backups(dir.path()).is_empty());
        }
    }

    #[test]
    fn a_file_changed_since_the_preview_is_not_written() {
        let dir = tempfile::tempdir().unwrap();
        let target = target(dir.path(), Provider::Claude);
        fs::write(&target.file, "{}").unwrap();
        let seen = preview(&target).unwrap().fingerprint;
        fs::write(&target.file, r#"{"model":"y"}"#).unwrap();
        assert_eq!(install(&target, &seen), Err(HookError::SettingsChanged));
        assert_eq!(
            fs::read_to_string(&target.file).unwrap(),
            r#"{"model":"y"}"#
        );
    }

    #[test]
    fn quotes_survive_each_shell() {
        assert_eq!(
            powershell_quote("a'b\u{2019}c $x `n"),
            "'a''b\u{2019}\u{2019}c $x `n'"
        );
        assert_eq!(sh_quote("a'b $x"), "'a'\\''b $x'");
    }

    /// The real shell runs the real line with Solmarin's program gone.
    #[test]
    fn the_line_is_silent_and_succeeds_when_solmarin_is_gone() {
        let dir = tempfile::tempdir().unwrap();
        let odd = dir.path().join("Kïvori d'Ö \u{2019}q\u{2018} $x (1) [2]");
        fs::create_dir_all(&odd).unwrap();
        let line = guard(&target(&odd, Provider::Claude));
        let mut command = if cfg!(windows) {
            let mut command = std::process::Command::new("powershell.exe");
            command.args(["-NoProfile", "-NonInteractive", "-Command"]);
            command
        } else {
            let mut command = std::process::Command::new("/bin/sh");
            command.arg("-c");
            command
        };
        let output = command.arg(line).output().unwrap();
        assert!(output.status.success());
        assert_eq!(output.stdout, b"");
        assert_eq!(String::from_utf8_lossy(&output.stderr), "");
    }

    #[cfg(unix)]
    #[test]
    fn a_private_file_stays_private_and_a_linked_one_stays_linked() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let real = dir.path().join("dotfiles.json");
        fs::write(&real, "{}").unwrap();
        fs::set_permissions(&real, fs::Permissions::from_mode(0o600)).unwrap();
        let target = target(dir.path(), Provider::Claude);
        std::os::unix::fs::symlink(&real, &target.file).unwrap();
        add_lines(&target);
        assert!(fs::symlink_metadata(&target.file).unwrap().is_symlink());
        for path in [real, backups(dir.path()).remove(0)] {
            let mode = fs::metadata(path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
    }

    #[cfg(windows)]
    #[test]
    fn a_private_file_and_its_copy_keep_its_access_list() {
        let dir = tempfile::tempdir().unwrap();
        let target = target(dir.path(), Provider::Claude);
        fs::write(&target.file, "{}").unwrap();
        let user = std::env::var("USERNAME").unwrap();
        let icacls = |args: &[&str], file: &Path| {
            let output = std::process::Command::new("icacls")
                .arg(file)
                .args(args)
                .output()
                .unwrap();
            assert!(output.status.success());
            // The listing starts with the file's own name.
            String::from_utf8_lossy(&output.stdout)
                .replace(&file.to_string_lossy().into_owned(), "")
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
        };
        icacls(
            &["/inheritance:r", "/grant:r", &format!("{user}:F")],
            &target.file,
        );
        let wanted = icacls(&[], &target.file);
        add_lines(&target);
        assert_eq!(icacls(&[], &target.file), wanted);
        assert_eq!(icacls(&[], &backups(dir.path()).remove(0)), wanted);
    }

    #[test]
    fn settings_writes_keep_exact_numbers_for_each_tool() {
        let dir = tempfile::tempdir().unwrap();
        for provider in [Provider::Claude, Provider::Codex, Provider::Antigravity] {
            let target = target(dir.path(), provider);
            fs::create_dir_all(target.file.parent().unwrap()).unwrap();
            fs::write(
                &target.file,
                r#"{"other":[18446744073709551617,0.1,1.0,1e3],"$serde_json::private::Number":"personal"}"#,
            )
            .unwrap();
            add_lines(&target);
            let written = fs::read_to_string(&target.file).unwrap();
            for number in ["18446744073709551617", "0.1", "1.0", "1e+3"] {
                assert!(
                    written
                        .lines()
                        .any(|line| line.trim().trim_end_matches(',') == number),
                    "{provider:?} changed {number}"
                );
            }
            assert!(written.contains(r#""$serde_json::private::Number": "personal""#));
        }
        let plugin = target(dir.path(), Provider::OpenCode);
        let personal = "const big = 18446744073709551617n; const decimals = [0.1, 1.0, 1e3];";
        fs::create_dir_all(plugin.file.parent().unwrap()).unwrap();
        fs::write(&plugin.file, personal).unwrap();
        assert_eq!(preview(&plugin).unwrap_err(), HookError::SettingsUnreadable);
        assert_eq!(fs::read_to_string(&plugin.file).unwrap(), personal);
    }

    #[test]
    fn a_replacement_that_fails_halfway_puts_the_old_file_back() {
        let dir = tempfile::tempdir().unwrap();
        let path = |name: &str| dir.path().join(name);
        let (target, new, backup) = (path("settings.json"), path("new"), path("backup"));
        fs::write(&target, "old").unwrap();
        fs::write(&new, "new").unwrap();
        let halfway = |target: &Path, _: &Path, backup: &Path| {
            fs::rename(target, backup)?;
            Err(io::Error::other("injected"))
        };
        assert_eq!(
            replace_or_restore(&target, &new, &backup, b"old", halfway),
            Err(HookError::Failed)
        );
        assert_eq!(fs::read_to_string(&target).unwrap(), "old");

        // A failure that left the file alone changes nothing.
        fs::write(&backup, "older").unwrap();
        let at_once = |_: &Path, _: &Path, _: &Path| Err(io::Error::other("injected"));
        assert_eq!(
            replace_or_restore(&target, &new, &backup, b"old", at_once),
            Err(HookError::Failed)
        );
        assert_eq!(fs::read_to_string(&target).unwrap(), "old");
        assert_eq!(fs::read_to_string(&backup).unwrap(), "older");
    }

    #[test]
    fn a_save_between_the_final_check_and_replacement_is_reported_with_its_copy() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("settings.json");
        let staged = dir.path().join("new");
        let backup = dir.path().join("backup");
        fs::write(&target, "old").unwrap();
        fs::write(&staged, "Solmarin's version").unwrap();
        let replace = |target: &Path, new: &Path, backup: &Path| {
            fs::write(target, "other program's version")?;
            replace_keeping_backup(target, new, backup)
        };
        assert_eq!(
            replace_or_restore(&target, &staged, &backup, b"old", replace),
            Err(HookError::ReplacedNewer {
                file: target,
                backup: backup.clone()
            })
        );
        assert_eq!(
            fs::read_to_string(&backup).unwrap(),
            "other program's version"
        );
    }

    #[test]
    fn an_old_file_that_cannot_be_put_back_is_named() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("folder");
        fs::create_dir(&folder).unwrap();
        let (target, backup) = (folder.join("settings.json"), dir.path().join("backup"));
        let lost = HookError::NotRestored {
            file: target.clone(),
            backup: backup.clone(),
        };
        let failed = Err(lost.clone());

        // Another program saved its own file in the meantime: it is not replaced.
        fs::write(&target, "old").unwrap();
        let theirs = |target: &Path, _: &Path, backup: &Path| {
            fs::rename(target, backup)?;
            fs::write(target, "theirs")?;
            Err(io::Error::other("injected"))
        };
        assert_eq!(
            replace_or_restore(&target, &target, &backup, b"old", theirs),
            failed
        );
        assert_eq!(fs::read_to_string(&target).unwrap(), "theirs");
        assert_eq!(fs::read_to_string(&backup).unwrap(), "old");

        // Putting it back fails too.
        fs::remove_file(&backup).unwrap();
        fs::write(&target, "old").unwrap();
        let gone = |target: &Path, _: &Path, backup: &Path| {
            fs::rename(target, backup)?;
            let folder = target.parent().unwrap();
            fs::remove_dir(folder)?;
            fs::write(folder, "in the way")?;
            Err(io::Error::other("injected"))
        };
        assert_eq!(
            replace_or_restore(&target, &target, &backup, b"old", gone),
            failed
        );
        assert_eq!(fs::read_to_string(&backup).unwrap(), "old");
        assert_eq!(
            lost.report(),
            format!(
                "settingsNotRestored:{}\n{}",
                backup.display(),
                target.display()
            )
        );
    }

    #[test]
    fn review_is_required_again_if_the_proposed_copy_path_is_taken() {
        let dir = tempfile::tempdir().unwrap();
        let target = target(dir.path(), Provider::Claude);
        fs::write(&target.file, "{}\n").unwrap();
        let shown = preview(&target).unwrap();
        let first = shown.backup.unwrap();
        fs::write(&first, "keep me").unwrap();
        assert_eq!(
            install(&target, &shown.fingerprint),
            Err(HookError::SettingsChanged)
        );
        assert_eq!(fs::read_to_string(&target.file).unwrap(), "{}\n");
        assert_eq!(fs::read_to_string(&first).unwrap(), "keep me");
        let shown = preview(&target).unwrap();
        install(&target, &shown.fingerprint).unwrap();
        assert_eq!(fs::read_to_string(shown.backup.unwrap()).unwrap(), "{}\n");
    }

    #[cfg(unix)]
    #[test]
    fn the_unix_settings_file_is_still_live_when_its_backup_is_ready() {
        for can_link in [true, false] {
            let dir = tempfile::tempdir().unwrap();
            let target = dir.path().join("settings.json");
            let staged = stage(&target, b"new").unwrap();
            let backup = dir.path().join("backup");
            fs::write(&target, b"old").unwrap();

            replace_keeping_backup_by(
                &target,
                &staged,
                &backup,
                |from, to| {
                    if can_link {
                        fs::hard_link(from, to)
                    } else {
                        Err(io::ErrorKind::Unsupported.into())
                    }
                },
                |new, live| {
                    assert_eq!(fs::read(live).as_deref().ok(), Some(b"old".as_slice()));
                    assert_eq!(fs::read(&backup)?, b"old");
                    fs::rename(new, live)?;
                    assert_eq!(fs::read(live)?, b"new");
                    Ok(())
                },
            )
            .unwrap();
            assert_eq!(fs::read(&backup).unwrap(), b"old");
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_unix_save_after_linking_the_backup_is_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("settings.json");
        let staged = stage(&target, b"Solmarin's version").unwrap();
        let other = stage(&target, b"other program's version").unwrap();
        let backup = dir.path().join("backup");
        fs::write(&target, b"old").unwrap();

        let result = replace_keeping_backup_by(
            &target,
            &staged,
            &backup,
            |from, to| {
                fs::hard_link(from, to)?;
                fs::rename(&other, from)
            },
            |_, _| panic!("the live settings file changed"),
        );
        assert!(result.is_err());
        assert_eq!(fs::read(&target).unwrap(), b"other program's version");
        assert_eq!(fs::read(&backup).unwrap(), b"old");
    }

    #[cfg(unix)]
    #[test]
    fn the_displaced_unix_file_itself_becomes_the_copy() {
        use std::os::unix::fs::MetadataExt;

        let dir = tempfile::tempdir().unwrap();
        let target = target(dir.path(), Provider::Claude);
        fs::write(&target.file, "{}\n").unwrap();
        let before = fs::metadata(&target.file).unwrap().ino();
        let shown = preview(&target).unwrap();
        install(&target, &shown.fingerprint).unwrap();
        assert_eq!(fs::metadata(shown.backup.unwrap()).unwrap().ino(), before);
        assert_ne!(fs::metadata(&target.file).unwrap().ino(), before);
    }

    #[test]
    fn a_file_changed_while_the_new_one_was_written_is_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        let target = target(dir.path(), Provider::Claude);
        let ours = json!({"ours": true});
        for before in [Some("{}"), None] {
            let _ = fs::remove_file(&target.file);
            if let Some(before) = before {
                fs::write(&target.file, before).unwrap();
            }
            let loaded = load(&target.file).unwrap();
            fs::write(&target.file, r#"{"theirs":true}"#).unwrap();
            assert_eq!(
                write(&target.file, &loaded, &ours, None),
                Err(HookError::SettingsChanged)
            );
            assert_eq!(read(&target.file), json!({"theirs": true}));
            assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
        }
    }

    /// A folder link that points somewhere else by the time of writing.
    #[test]
    fn a_link_that_moved_while_the_new_file_was_written_is_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        let (first, second) = (dir.path().join("first"), dir.path().join("second"));
        let link = dir.path().join("link");
        for folder in [&first, &second] {
            fs::create_dir(folder).unwrap();
            fs::write(folder.join("settings.json"), "{}").unwrap();
        }
        let point = |to: &Path| {
            #[cfg(unix)]
            std::os::unix::fs::symlink(to, &link).unwrap();
            #[cfg(windows)]
            assert!(std::process::Command::new("cmd")
                .args(["/C", "mklink", "/J"])
                .args([&link, &to.to_path_buf()])
                .output()
                .unwrap()
                .status
                .success());
        };
        point(&first);
        let file = link.join("settings.json");
        let loaded = load(&file).unwrap();
        fs::remove_dir(&link)
            .or_else(|_| fs::remove_file(&link))
            .unwrap();
        point(&second);
        assert_eq!(
            write(&file, &loaded, &json!({"ours": true}), None),
            Err(HookError::SettingsChanged)
        );
        for folder in [first, second] {
            assert_eq!(
                fs::read_to_string(folder.join("settings.json")).unwrap(),
                "{}"
            );
        }
    }

    /// The same, moved between the preview and the person's yes, and with no settings file yet.
    #[test]
    fn a_link_that_moved_since_the_preview_is_left_alone() {
        for before in [Some("{}"), None] {
            let dir = tempfile::tempdir().unwrap();
            let (first, second) = (dir.path().join("first"), dir.path().join("second"));
            let link = dir.path().join("link");
            for folder in [&first, &second] {
                fs::create_dir(folder).unwrap();
                if let Some(before) = before {
                    fs::write(folder.join("settings.json"), before).unwrap();
                }
            }
            let point = |to: &Path| {
                #[cfg(unix)]
                std::os::unix::fs::symlink(to, &link).unwrap();
                #[cfg(windows)]
                assert!(std::process::Command::new("cmd")
                    .args(["/C", "mklink", "/J"])
                    .args([&link, &to.to_path_buf()])
                    .output()
                    .unwrap()
                    .status
                    .success());
            };
            point(&first);
            let target = target(&link, Provider::Claude);
            let seen = preview(&target).unwrap().fingerprint;
            let loaded = load(&target.file).unwrap();
            fs::remove_dir(&link)
                .or_else(|_| fs::remove_file(&link))
                .unwrap();
            point(&second);
            assert_eq!(
                install(&target, &seen),
                Err(HookError::SettingsChanged),
                "{before:?}"
            );
            assert_eq!(
                write(&target.file, &loaded, &json!({"ours": true}), None),
                Err(HookError::SettingsChanged),
                "{before:?}"
            );
            for folder in [first, second] {
                let found = fs::read_to_string(folder.join("settings.json")).ok();
                assert_eq!(found.as_deref(), before);
                assert_eq!(
                    fs::read_dir(folder).unwrap().count(),
                    usize::from(before.is_some())
                );
            }
        }
    }

    #[test]
    fn a_new_file_never_replaces_one_that_appeared() {
        let dir = tempfile::tempdir().unwrap();
        let (source, there) = (dir.path().join("source"), dir.path().join("there"));
        for place in [place_new, copy_new] {
            fs::write(&source, "ours").unwrap();
            fs::write(&there, "theirs").unwrap();
            let refused = place(&source, &there).unwrap_err();
            assert_eq!(refused.kind(), io::ErrorKind::AlreadyExists);
            assert_eq!(fs::read_to_string(&there).unwrap(), "theirs");
            fs::remove_file(&there).unwrap();
            place(&source, &there).unwrap();
            assert_eq!(fs::read_to_string(&there).unwrap(), "ours");
        }

        // The same for a settings file that appeared after the last look.
        let target = target(dir.path(), Provider::Claude);
        let loaded = load(&target.file).unwrap();
        fs::write(&target.file, "theirs").unwrap();
        fs::write(&source, "ours").unwrap();
        assert_eq!(put(&loaded, &source, None), Err(HookError::SettingsChanged));
        assert_eq!(fs::read_to_string(&target.file).unwrap(), "theirs");
    }

    #[test]
    fn a_staged_file_is_new_and_a_file_of_another_is_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        let target = target(dir.path(), Provider::Claude);
        let theirs = dir.path().join("settings.json.solmarin-new");
        fs::write(&theirs, "theirs").unwrap();
        add_lines(&target);
        assert_eq!(fs::read_to_string(&theirs).unwrap(), "theirs");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2, "none is left");

        let one = stage(&target.file, b"one").unwrap();
        let two = stage(&target.file, b"two").unwrap();
        assert_ne!(one, two);
        assert_eq!(fs::read(one).unwrap(), b"one");
    }

    #[test]
    fn a_copy_that_fails_removes_only_what_it_wrote() {
        let dir = tempfile::tempdir().unwrap();
        let (source, target) = (dir.path().join("source"), dir.path().join("target"));
        fs::write(&source, "ours").unwrap();
        let halfway = |file: &mut fs::File, bytes: &[u8]| {
            file.write_all(&bytes[..2])?;
            Err(io::Error::other("injected"))
        };
        assert!(copy_new_by(&source, &target, halfway).is_err());
        assert!(!target.exists());
        // Another program saved its own file there before the copy failed.
        let replaced = |_: &mut fs::File, _: &[u8]| {
            fs::write(&target, "theirs")?;
            Err(io::Error::other("injected"))
        };
        assert!(copy_new_by(&source, &target, replaced).is_err());
        assert_eq!(fs::read_to_string(&target).unwrap(), "theirs");
    }

    #[test]
    fn a_link_to_nothing_is_not_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let target = target(dir.path(), Provider::Claude);
        let gone = dir.path().join("gone");
        #[cfg(unix)]
        std::os::unix::fs::symlink(&gone, &target.file).unwrap();
        // A file link needs special rights on Windows; a folder junction does not.
        #[cfg(windows)]
        {
            fs::create_dir(&gone).unwrap();
            let made = std::process::Command::new("cmd")
                .args(["/C", "mklink", "/J"])
                .args([&target.file, &gone])
                .output()
                .unwrap();
            assert!(made.status.success());
            fs::remove_dir(&gone).unwrap();
        }
        assert_eq!(preview(&target), Err(HookError::SettingsLinkBroken));
        assert_eq!(remove(&target), Err(HookError::SettingsLinkBroken));
        assert_eq!(state(&target), HookState::Unreadable);
        assert!(fs::symlink_metadata(&target.file).unwrap().is_symlink());
    }

    #[test]
    fn an_event_the_installed_version_does_not_know_is_left_out() {
        let dir = tempfile::tempdir().unwrap();
        let with = |version| Target {
            version,
            ..target(dir.path(), Provider::Claude)
        };
        let has = |version, event: &str| {
            let lines = preview(&with(version)).unwrap().lines;
            lines.contains(&format!("\"{event}\""))
        };
        for (version, interrupt) in [
            (None, false),
            (Some((2, 1, 334)), false),
            (Some((2, 1, 335)), true),
            (Some((3, 0, 0)), true),
        ] {
            assert_eq!(has(version, "Interrupt"), interrupt, "{version:?}");
            assert!(has(version, "StopFailure"), "{version:?}");
        }
        assert!(has(Some((2, 1, 78)), "StopFailure"));
        assert!(!has(Some((2, 1, 77)), "StopFailure"));

        // After an upgrade the lines are offered again; before the version is known they are not.
        add_lines(&with(Some((2, 1, 334))));
        assert_eq!(state(&with(Some((2, 1, 334)))), HookState::Installed);
        assert_eq!(state(&with(None)), HookState::Installed);
        assert_eq!(state(&with(Some((2, 1, 335)))), HookState::Outdated);
        add_lines(&with(Some((2, 1, 335))));
        assert_eq!(state(&with(Some((2, 1, 335)))), HookState::Installed);
        assert_eq!(state(&with(None)), HookState::Installed);
        assert_eq!(state(&with(Some((2, 1, 334)))), HookState::Outdated);

        // Below the oldest version alerts are made for, a failed turn's line is offered for removal.
        add_lines(&with(Some((2, 1, 334))));
        assert_eq!(state(&with(Some((2, 1, 77)))), HookState::Outdated);
        add_lines(&with(Some((2, 1, 77))));
        assert_eq!(state(&with(Some((2, 1, 77)))), HookState::Installed);
        // With the version unknown again, the lines are right as they are.
        assert_eq!(state(&with(None)), HookState::Installed);
        assert_eq!(state(&with(Some((2, 1, 78)))), HookState::Outdated);
    }
}
