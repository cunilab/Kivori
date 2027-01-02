//! OpenCode's standalone usage commands and its global event plugin.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

use serde::Deserialize;

use super::{command_json, HookInput, HookSpec, ReadContext, Tool, Version, READ_MARKER};
use crate::ai::model::{
    LimitsStatus, TokensToday, UsageProblem, UsageRead, UsageWindow, WindowKind,
};
use crate::ai::sessions::AgentEvent;

pub struct OpenCode;

impl Tool for OpenCode {
    fn program(&self) -> &'static str {
        "opencode"
    }

    fn hook_file(&self, config_dir: &Path) -> PathBuf {
        config_dir.join("plugins/solmarin/index.js")
    }

    fn hooks(&self) -> &'static [HookSpec] {
        &[]
    }

    fn minimum_version(&self) -> Option<Version> {
        Some((2, 6, 7))
    }

    fn event(&self, _: &HookInput) -> Option<AgentEvent> {
        None
    }
    fn agent<'a>(&self, _: &'a HookInput) -> Option<&'a str> {
        None
    }

    fn read_usage(&self, context: &ReadContext<'_>) -> Result<Vec<UsageWindow>, UsageProblem> {
        self.read_report(context).map(|report| report.windows)
    }

    fn read_report(&self, context: &ReadContext<'_>) -> Result<UsageRead, UsageProblem> {
        let started = Instant::now();
        let mut stats = command(context);
        stats.args(["stats", "--days", "0", "--json", "--standalone"]);
        let stats: Result<Stats, _> = command_json(stats, context, context.timeout);
        let mut limits = command(context);
        limits.args([
            "api",
            "get",
            "/api/experimental/usage/limits",
            "--standalone",
        ]);
        let remaining = context.timeout.saturating_sub(started.elapsed());
        let limits: Option<LimitsReply> = (!remaining.is_zero())
            .then(|| command_json(limits, context, remaining).ok())
            .flatten();
        let (limits, windows) = limits_report(limits);
        let tokens_today = stats.ok().map(|stats| stats.tokens.today());
        if tokens_today.is_none() && limits == LimitsStatus::Unavailable {
            return Err(UsageProblem::NoAnswer);
        }
        Ok(UsageRead {
            windows,
            tokens_today,
            limits,
            ..UsageRead::default()
        })
    }

    fn signed_in(&self, _: &ReadContext<'_>) -> Option<bool> {
        None
    }
}

fn command(context: &ReadContext<'_>) -> Command {
    let mut command = Command::new(context.program);
    command.current_dir(context.work_dir).env(READ_MARKER, "1");
    if let Some(folder) = context.folder {
        command.env("OPENCODE_CONFIG_DIR", folder);
    }
    command
}

#[derive(Deserialize)]
struct Stats {
    tokens: Tokens,
}

#[derive(Deserialize)]
struct Tokens {
    input: u64,
    output: u64,
    reasoning: u64,
    cache: Cache,
}

#[derive(Deserialize)]
struct Cache {
    read: u64,
    write: u64,
}

impl Tokens {
    fn today(self) -> TokensToday {
        TokensToday {
            total: self
                .input
                .saturating_add(self.output)
                .saturating_add(self.reasoning),
            cache_read: self.cache.read,
            cache_write: self.cache.write,
        }
    }
}

#[derive(Deserialize)]
struct LimitsReply {
    data: serde_json::Value,
}

fn limits_report(reply: Option<LimitsReply>) -> (LimitsStatus, Vec<UsageWindow>) {
    match reply.map(|reply| reply.data) {
        Some(serde_json::Value::Null) => (LimitsStatus::Unlimited, Vec::new()),
        Some(data) => {
            let windows = serde_json::from_value::<Limits>(data)
                .map(Limits::windows)
                .unwrap_or_default();
            if windows.is_empty() {
                (LimitsStatus::Unavailable, windows)
            } else {
                (LimitsStatus::Reported, windows)
            }
        }
        None => (LimitsStatus::Unavailable, Vec::new()),
    }
}

#[derive(Deserialize)]
struct Limits {
    go: Option<Go>,
    budgets: Vec<Budget>,
}

#[derive(Deserialize)]
struct Go {
    rolling: Meter,
    weekly: Meter,
    monthly: Meter,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Meter {
    percent: f64,
    resets_at: u64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Budget {
    spent: f64,
    limit: f64,
    resets_at: u64,
}

impl Limits {
    fn windows(self) -> Vec<UsageWindow> {
        let mut windows = Vec::new();
        if let Some(go) = self.go {
            for (meter, kind, minutes) in [
                (go.rolling, WindowKind::FiveHour, Some(300)),
                (go.weekly, WindowKind::Weekly, Some(7 * 24 * 60)),
                (go.monthly, WindowKind::Monthly, None),
            ] {
                if (0.0..=100.0).contains(&meter.percent) {
                    windows.push(UsageWindow {
                        kind,
                        label: None,
                        used_percent: meter.percent,
                        resets_at: Some(meter.resets_at),
                        window_minutes: minutes,
                    });
                }
            }
        }
        for budget in self.budgets {
            let used_percent = budget.spent / budget.limit * 100.0;
            if budget.limit > 0.0 && budget.spent >= 0.0 && used_percent.is_finite() {
                windows.push(UsageWindow {
                    kind: WindowKind::Budget,
                    label: None,
                    used_percent,
                    resets_at: Some(budget.resets_at),
                    window_minutes: None,
                });
            }
        }
        windows.sort_by(|a, b| b.used_percent.total_cmp(&a.used_percent));
        windows
    }
}

pub const PLUGIN_HEADER: &str = "// Managed by Solmarin. Agent alerts only.\n";

pub fn plugin(account: &str, endpoint: &Path, program: &Path) -> String {
    plugin_with_body(account, endpoint, program, "", QUEUE, PARENT_EVENT)
}

pub fn legacy_plugin(account: &str, endpoint: &Path, program: &Path) -> String {
    plugin_with_body(
        account,
        endpoint,
        program,
        SERIAL_SETUP,
        OLD_QUEUE,
        OLD_PARENT_EVENT,
    )
}

pub fn previous_plugin(account: &str, endpoint: &Path, program: &Path) -> String {
    plugin_with_body(
        account,
        endpoint,
        program,
        SERIAL_SETUP,
        PREVIOUS_QUEUE,
        PREVIOUS_PARENT_EVENT,
    )
}

fn plugin_with_body(
    account: &str,
    endpoint: &Path,
    program: &Path,
    setup: &str,
    queue: &str,
    parent_event: &str,
) -> String {
    let endpoint = serde_json::Value::String(endpoint.to_string_lossy().into_owned());
    let account = serde_json::Value::String(account.into());
    let program = serde_json::Value::String(program.to_string_lossy().into_owned())
        .to_string()
        .replace('\u{2028}', "\\u2028")
        .replace('\u{2029}', "\\u2029");
    let enqueue = if setup.is_empty() { "" } else { SERIAL_ENQUEUE };
    format!("{PLUGIN_HEADER}// Desktop program: {program}\nconst endpointFile = {endpoint};\nconst account = {account};\n{PLUGIN_START}{setup}{queue}{PLUGIN_SUBSCRIBE}{parent_event}{enqueue}{PLUGIN_END}")
}

// Keep both shipped bodies for exact ownership checks on upgrade.
const SERIAL_SETUP: &str = r#"    const queue = [];
    let sending = false;
"#;

const OLD_QUEUE: &str = r#"    async function flush() {
      sending = true;
      try {
        while (queue.length && !stop.signal.aborted) await send(queue.shift(), stop.signal);
      } finally {
        sending = false;
      }
    }"#;

const PREVIOUS_QUEUE: &str = r#"    function remember(session, parent) {
      if (!parents.has(session) && parents.size >= 4096) parents.delete(parents.keys().next().value);
      parents.set(session, parent);
    }
    let lookupPending = false;
    async function parentOf(session) {
      if (parents.has(session)) return parents.get(session);
      if (lookupPending || typeof ctx.session?.get !== "function") return undefined;
      lookupPending = true;
      const found = Promise.resolve().then(() => ctx.session.get({ sessionID: session }))
        .then((info) => {
          if (info?.id !== session) return undefined;
          if (info.parentID != null && !id(info.parentID)) return undefined;
          remember(session, info.parentID ?? null);
          return parents.get(session);
        }).catch(() => undefined).finally(() => { lookupPending = false; });
      let timer;
      try {
        return await Promise.race([found, new Promise((resolve) => { timer = setTimeout(resolve, 100); })]);
      } finally {
        clearTimeout(timer);
      }
    }
    async function flush() {
      sending = true;
      try {
        while (queue.length && !stop.signal.aborted) {
          const report = queue.shift();
          let root = report.session;
          for (let depth = 0; depth < 32; depth++) {
            const parent = await parentOf(root);
            if (parent === undefined) break;
            if (parent === null) {
              if (root !== report.session) {
                report.agent = report.session;
                report.session = root;
                if (["finished", "failed", "interrupted", "ended"].includes(report.event)) report.event = "agentEnded";
              }
              await send(report, stop.signal);
              break;
            }
            root = parent;
          }
        }
      } finally {
        sending = false;
      }
    }"#;

const OLD_PARENT_EVENT: &str = r#"          if (e.type === "session.created") {
            if (id(d?.sessionID) && id(d?.parentID)) {
              if (parents.size >= 4096) parents.delete(parents.keys().next().value);
              parents.set(d.sessionID, d.parentID);
            }
            continue;
          }
          let event = types.get(e.type);
          if (!event || !id(e.id) || !d) continue;
          let session = e.type === "form.created" ? d.form?.sessionID : d.sessionID;
          if (!id(session)) continue;
          const question_call = e.type === "form.created" ? d.form?.id :
            e.type === "permission.replied" ? d.requestID : d.id;
          if ((event === "questionShown" || event === "questionAnswered") && !id(question_call)) continue;
          const child = session;
          for (let depth = 0; depth < 32 && parents.has(session); depth++) session = parents.get(session);
          const agent = child === session ? undefined : child;
          if (e.type === "session.deleted") parents.delete(child);
          if (agent && ["finished", "failed", "interrupted", "ended"].includes(event)) event = "agentEnded";
          if (queue.length < 64 && !seen.has(e.id)) {
            if (seen.size >= 2048) seen.delete(seen.keys().next().value);
            seen.add(e.id);
            queue.push({ provider: "opencode", account, session, agent, event,"#;

const PREVIOUS_PARENT_EVENT: &str = r#"          if (e.type === "session.created") {
            if (id(d?.sessionID)) remember(d.sessionID, id(d.parentID) ? d.parentID : null);
            continue;
          }
          const event = types.get(e.type);
          if (!event || !id(e.id) || !d) continue;
          const session = e.type === "form.created" ? d.form?.sessionID : d.sessionID;
          if (!id(session)) continue;
          if (id(d.parentID)) remember(session, d.parentID);
          const question_call = e.type === "form.created" ? d.form?.id :
            e.type === "permission.replied" ? d.requestID : d.id;
          if ((event === "questionShown" || event === "questionAnswered") && !id(question_call)) continue;
          if (queue.length < 64 && !seen.has(e.id)) {
            if (seen.size >= 2048) seen.delete(seen.keys().next().value);
            seen.add(e.id);
            queue.push({ provider: "opencode", account, session, event,"#;

const QUEUE: &str = r#"    const active = new Set();
    const lookups = new Map();
    const questions = new Map();

    function remember(session, parent) {
      if (!parents.has(session) && parents.size >= 4096) parents.delete(parents.keys().next().value);
      parents.set(session, parent);
    }

    async function lookupParent(session) {
      let timer;
      try {
        const found = await Promise.race([
          Promise.resolve().then(() => ctx.session?.get?.({ sessionID: session })).catch(() => undefined),
          new Promise((resolve) => { timer = setTimeout(resolve, 1000); }),
        ]);
        if (parents.has(session)) return parents.get(session);
        if (found?.id === session && (found.parentID == null || id(found.parentID))) {
          const parent = found.parentID ?? null;
          remember(session, parent);
          return parent;
        }
      } finally {
        clearTimeout(timer);
        lookups.delete(session);
      }
    }

    async function rootOf(session) {
      let root = session;
      for (let depth = 0; depth < 32; depth++) {
        if (!parents.has(root) && !lookups.has(root)) lookups.set(root, lookupParent(root));
        const parent = parents.has(root) ? parents.get(root) : await lookups.get(root);
        if (parent === undefined) return undefined;
        if (parent === null) return root;
        root = parent;
      }
    }

    async function forward(report) {
      const origin = report.session;
      let root;
      if (report.question_call) {
        const key = JSON.stringify([origin, report.question_call]);
        if (!questions.has(key)) {
          if (questions.size >= 2048) questions.delete(questions.keys().next().value);
          questions.set(key, rootOf(origin));
        }
        root = await questions.get(key);
      } else {
        root = await rootOf(origin);
      }
      const terminal = ["finished", "failed", "interrupted", "ended"].includes(report.event);
      if (!root && !terminal && !report.question_call) return;
      if (root !== origin) {
        report.agent = origin;
        report.session = root ?? origin;
        // An unclassified finish can clear that agent's wait, but cannot finish the main turn.
        if (terminal) report.event = "agentEnded";
      }
      await send(report, stop.signal);
    }"#;

const PARENT_EVENT: &str = r#"          if (e.type === "session.created") {
            if (id(d?.sessionID)) remember(d.sessionID, id(d.parentID) ? d.parentID : null);
            continue;
          }
          const event = types.get(e.type);
          if (!event || !id(e.id) || !d || seen.has(e.id)) continue;
          const session = e.type === "form.created" ? d.form?.sessionID : d.sessionID;
          if (!id(session)) continue;
          if (id(d.parentID)) remember(session, d.parentID);
          const question_call = e.type === "form.created" ? d.form?.id :
            e.type === "permission.replied" ? d.requestID : d.id;
          if (event.startsWith("question") && !id(question_call)) continue;
          if (seen.size >= 2048) seen.delete(seen.keys().next().value);
          seen.add(e.id);
          const at = Date.now();
          // Backpressure applies to this subscriber only. Keep the events while lookups run.
          if (active.size >= 16) await Promise.race(active);
          if (stop.signal.aborted) break;
          const work = forward({ provider: "opencode", account, session, event,
            question_call: event.startsWith("question") ? question_call : undefined,
            source_event: e.id, at }).catch(() => {}).finally(() => active.delete(work));
          active.add(work);"#;

const PLUGIN_START: &str = r#"
import { open } from "node:fs/promises";
import { createConnection } from "node:net";

const types = new Map([
  ["session.execution.started", "started"],
  ["session.execution.succeeded", "finished"],
  ["session.execution.failed", "failed"],
  ["session.execution.interrupted", "interrupted"],
  ["session.deleted", "ended"],
  ["permission.asked", "questionShown"],
  ["permission.replied", "questionAnswered"],
  ["form.created", "questionShown"],
  ["form.replied", "questionAnswered"],
  ["form.cancelled", "questionAnswered"],
]);
const id = (value) => typeof value === "string" && /^[\x20-\x7e]{1,128}$/.test(value);
const parents = new Map();
const seen = new Set();

async function send(report, signal) {
  let file;
  try {
    file = await open(endpointFile, "r");
    const buffer = Buffer.alloc(1024);
    const { bytesRead } = await file.read(buffer, 0, buffer.length, 0);
    const { port, token } = JSON.parse(buffer.toString("utf8", 0, bytesRead));
    if (signal.aborted || !Number.isInteger(port) || port < 1 || port > 65535 ||
        typeof token !== "string" || !/^[0-9a-f]{64}$/.test(token)) return;
    await new Promise((resolve) => {
      const socket = createConnection({ host: "127.0.0.1", port, signal });
      socket.on("error", () => {});
      socket.once("close", resolve);
      socket.setTimeout(150, () => socket.destroy());
      socket.once("connect", () => socket.end(JSON.stringify({ ...report, token }) + "\n"));
    });
  } catch {
    // Closing Solmarin or restarting the desktop simply drops this event.
  } finally {
    await file?.close().catch(() => {});
  }
}

export default {
  id: "solmarin",
  setup(ctx) {
    if (process.env.SOLMARIN_USAGE_READ !== undefined) return;
    const stop = new AbortController();
"#;

const PLUGIN_SUBSCRIBE: &str = r#"
    async function listen() {
      try {
        for await (const e of ctx.event.subscribe({ signal: stop.signal })) {
          const d = e.data;
"#;

const SERIAL_ENQUEUE: &str = r#"
              question_call: event.startsWith("question") ? question_call : undefined,
              source_event: e.id, at: Date.now() });
            if (!sending) void flush().catch(() => {});
          }"#;

const PLUGIN_END: &str = r#"
        }
      } catch {
        // Subscription and teardown failures stay inside this plugin.
      }
    }
    void listen();
    return () => stop.abort();
  },
};
"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_stats_and_limits_count_as_no_answer() {
        let dir = tempfile::tempdir().unwrap();
        let context = ReadContext {
            program: &dir.path().join("missing"),
            home: dir.path(),
            folder: Some(dir.path()),
            work_dir: dir.path(),
            timeout: std::time::Duration::from_secs(1),
            alerts: None,
        };
        assert!(matches!(
            OpenCode.read_report(&context),
            Err(UsageProblem::NoAnswer)
        ));
    }

    #[test]
    fn no_limit_leaves_tokens_and_cache_separate() {
        let stats: Stats = serde_json::from_str(
            r#"{"tokens":{"input":28959,"output":294,"reasoning":195,"cache":{"read":47872,"write":0}},"cost":0}"#,
        ).unwrap();
        assert_eq!(
            stats.tokens.today(),
            TokensToday {
                total: 29_448,
                cache_read: 47_872,
                cache_write: 0
            }
        );
        for (json, status) in [
            (r#"{"data":null}"#, LimitsStatus::Unlimited),
            (r#"{"data":{"future":"shape"}}"#, LimitsStatus::Unavailable),
            (
                r#"{"data":{"go":null,"budgets":[]}}"#,
                LimitsStatus::Unavailable,
            ),
            (r#"{}"#, LimitsStatus::Unavailable),
            ("failed", LimitsStatus::Unavailable),
        ] {
            let reply = serde_json::from_str::<LimitsReply>(json).ok();
            assert_eq!(limits_report(reply), (status, Vec::new()));
        }
        assert_eq!(limits_report(None), (LimitsStatus::Unavailable, Vec::new()));
    }

    #[test]
    fn go_and_console_use_their_reported_limits_and_reset_times() {
        let reply: LimitsReply = serde_json::from_str(
            r#"{"data":{"go":{
            "rolling":{"percent":20,"resetsAt":123},
            "weekly":{"percent":30,"resetsAt":456},
            "monthly":{"percent":40,"resetsAt":789}},
            "budgets":[{"limit":20,"spent":15,"resetsAt":987}]}}"#,
        )
        .unwrap();
        let (status, windows) = limits_report(Some(reply));
        assert_eq!(status, LimitsStatus::Reported);
        assert_eq!(
            windows
                .iter()
                .map(|window| (window.kind, window.used_percent, window.resets_at))
                .collect::<Vec<_>>(),
            [
                (WindowKind::Budget, 75.0, Some(987)),
                (WindowKind::Monthly, 40.0, Some(789)),
                (WindowKind::Weekly, 30.0, Some(456)),
                (WindowKind::FiveHour, 20.0, Some(123))
            ]
        );
    }
}
