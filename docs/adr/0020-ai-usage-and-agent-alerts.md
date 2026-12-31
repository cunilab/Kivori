# ADR-0020: AI usage and agent alerts from the official tools on this computer

- **Status:** Accepted
- **Date:** 2026-12-23, amended 2026-12-24 (Kivori finds the accounts)
- **Related:** [ADR-0015](./0015-app-updates-through-github-releases.md), [architecture.md, AI accounts and agent alerts](../architecture.md#ai-accounts-and-agent-alerts-adr-0020), [architecture.md, offline-first rule](../architecture.md#offline-first-rule)

## Context

Buoy, a second small desk device with a round screen, will show how much of an AI plan is left and when an agent needs the person. Its hardware has not arrived, so the desktop part and an on-screen preview come first. Kivori has to do this itself, without a helper app. The vendors do not allow other programs to collect or pass on their sign-ins, and the offline-first rule allows Kivori's own network code in one module only.

## Decision

**Accounts.** An account is one sign-in of one tool, told apart by its configuration folder: provider, a name of up to 16 characters, the folder, usage on or off, alerts on or off. `ai-accounts.json` in the app's data folder holds up to 12 of them, the folders of removed accounts, the folders a search could not check or will not ask about again, and no secret. A new tool is one file under `src/ai/providers/`, one `Provider` variant and its webview names.

**Finding accounts.** Kivori finds sign-ins itself. The first search runs when the person first opens the AI accounts page, not at app start, so a computer whose owner never opens it sees no new activity; "Look again" repeats it. Only the folders of this list that exist are looked at, the disk is never searched, and no file in a folder is opened:

| Tool        | Folder                                                  | Confirmed in                             |
| ----------- | ------------------------------------------------------- | ---------------------------------------- |
| Claude Code | `~/.claude`                                             | the tool's default                       |
| Claude Code | the one `CLAUDE_CONFIG_DIR` names in Kivori's own setup | the tool's variable                      |
| Claude Code | `<app data>/orca/claude-profiles/<id>/home`             | Orca, `claude-profile-paths.ts`          |
| Codex       | `~/.codex`                                              | the tool's default                       |
| Codex       | the one `CODEX_HOME` names in Kivori's own setup        | the tool's variable                      |
| Codex       | `<app data>/orca/codex-accounts/<id>/home`              | Orca, `codex-managed-home-path.ts`       |

`<app data>` is `%APPDATA%` on Windows, `~/Library/Application Support` on macOS and `$XDG_CONFIG_HOME` or `~/.config` on Linux. [Orca](https://github.com/stablyai/orca) paths are from its source at commit `9fa1205a` (`codex-home-paths.ts` for the three systems). Another app is one row in `src/ai/discovery.rs`, and Kivori works the same without any.

- A folder is asked about with the usage read below, four at a time. A folder that is already an account, or was one the person removed, is not asked about; this is checked again just before each start. The search and the account reads share one reservation by tool and real folder, so no folder is read twice at once: one added by hand while the search asks about it takes that answer as its first read.
- An account needs a sign-in that the tool itself confirmed. Plan limits show one. Without them, or with a possible charge, Kivori also asks the tool (`claude auth status --json`, or Codex's `account/read`) and only a plain yes counts.
- Confirmed: added with reading on, as "Claude", "Codex", then "Claude 2" and so on. Signed out, no account (also where Codex says that it needs none) or tool not installed: not shown.
- A read that was billed, or could not be confirmed free: with a confirmed sign-in, added with reading stopped, so it is never read again without consent. Without one, or when the account cannot be saved, not added: the folder is remembered, the page names it, and no later search asks about it, also after a restart. Adding it by hand still reads it.
- Any other answer, and no plan limits without an answer about the sign-in: not added, and the page names the folder. The names are saved, so a restart does not turn an unfinished search into "nothing found". The search does not repeat by itself; "Look again" asks these folders again.
- Two paths to one folder are one account. Accounts added by hand are not changed. Only adding by hand brings a removed folder back, however many were removed.
- Orca also keeps `<app data>/orca/codex-runtime-home/home` and names it in `CODEX_HOME` inside its terminals. Every write to its sign-in found in that source copies the sign-in of `~/.codex` or clears it, but its records can also name an Orca account as the owner, so it is not certain to be a copy. Kivori asks about it, when `CODEX_HOME` names it, only if `~/.codex` is not there, or Codex has just said that it is signed out: in this search, or, once `~/.codex` is an account, in that account's read that began no more than 15 minutes ago. No answer, an old one or any unclear one leaves it alone, and so does a removed `~/.codex` account.

**Usage** comes only from the official program, run with the account's folder. Kivori never opens a credential file.

- Claude Code: `claude -p` with `/usage` on standard input. This normally costs nothing, but print mode also calls the model: a skill or command named `usage`, the person's own or one in any folder above the working folder, would replace `/usage` and start a paid turn. So the read loads no user, project or local settings (`--setting-sources=`), turns hooks and any such skill off in a `--settings` file of its own, and allows no tools, one turn and 0.01 USD. That cap is Claude Code's own estimate, checked after spending starts, so every run is also checked:
  - It counts as free only when its result states a cost of exactly 0, and either states no model turn or the run says that the built-in command ran. Any other result stops reading that account until the person turns reading off and on.
  - A run without a result is tried again later when it says that the built-in command ran, or when its first line lists `usage` as a command and no skill of that name. A slow or offline computer ends like this. Otherwise reading stops.
  - A run that printed nothing is tried again after growing gaps, at most hourly, although nothing proves that no request was sent.
  - The fields these rules use are not in the public documentation. A missing one counts as no proof.
  - When Claude Code cannot get new numbers it may show saved ones, noted only as "Showing last-known usage". Such a run is a failed read, so the earlier numbers stay with their own time. This depends on the tool's wording.
- Codex: `codex app-server`, then `initialize`, `account/read` and `account/rateLimits/read`.
- Variables that would swap in another credential or server are removed first. The tool runs with the app's `PATH` and, after it, the folders Kivori searches for programs. Read every 5 minutes, and after an agent finishes (not within 30 s), never twice at once for one folder, at most 30 s per read. A window whose reset time has passed is out of date.

**Time.** Ages, waits and event order use the computer's running clock, which includes sleep and which nobody can set. Hooks and the app read the same one. The time of day is used only for display and against the reset times the tools report. Setting the computer's time therefore stops no read and loses no event. Time asleep does not count towards a session's limit.

**Event order.** Each hook is its own process, so reports arrive in any order. A session keeps its newest reports in the order their hooks started and is worked out from them again when one arrives. Older ones are folded into a checkpoint, and nothing from before it is taken. Limits still count from when Kivori heard a report. One case depends on arrival: a request heard after the end of its own subagent does not by itself show a session.

**Alerts.** Opt-in hook lines run `kivori-desktop kivori-agent-hook <tool> <account> <endpoint file>`. It leaves before any window code, sends the event, session and subagent identifiers, and the optional question call identifier to the running app over TCP on 127.0.0.1, and prints nothing. The app writes the port and a new 256-bit token to `ai-endpoint.json` at each start. The endpoint advertises support for question call IDs, unkeyed question permission notices and asynchronous questions. A forwarder that sees an older endpoint uses the original permission and resume events where applicable and skips question starts the receiver cannot track. The receiver accepts at most 4 KiB within 1 s, needs the token and never answers. The lines run in the background where the tool allows it, and a check before the program makes them silent when Kivori has been moved or removed.

**Hook lines** are added after the person agrees to alerts. Kivori never changes Claude Code or Codex settings by itself. It keeps a copy beside the file it replaces, with the same access rights. Kivori changes or removes only its entries and serializes settings writes, including Codex trust. It checks the path and bytes before replacing the file, then compares the displaced copy with the bytes it reviewed. If a save overlapped the replacement, the app names the file and the copy containing that save. A file that did not exist is created, and an old one put back, only where no file is. If writing fails and the old file cannot be put back, the app names both paths. Replacement warnings stay on the page until dismissed in that app session.

**One question for found accounts.** "Tell me when an agent needs me or finishes" is off until the person says yes. It comes only when the whole search is done, for all the accounts it found together. **Turn on alerts** opens a short window. **Show details** shows each fresh preview with the proposed Kivori lines, settings file and copy, or says that the file already has the lines. Each file is handled on its own. If a file fails, the page names it and continues with the other accounts. A later search that finds a new account asks again for that account only.

**Questions from tools.** A narrow background `PreToolUse` hook observes Claude Code's `AskUserQuestion` and `ExitPlanMode`, and Codex's `request_user_input` and `request_user_input_async` from version 0.180.0. Completion clears the wait for a blocking tool. An asynchronous question stays through tool completion, turn end and other work until the next `UserPromptSubmit`, an interrupt or session close. Codex's terminal question editor submits answers as user input. Skipping a question locally sends no input, so the alert can stay up to 30 minutes after the last news from the session. An unanswered question also expires after 30 minutes without news. Expiration ends the wait quietly. [Claude Code hooks](https://code.claude.com/docs/en/hooks#tools-that-require-user-interaction) · [Codex hook tool names](https://github.com/openai/codex/blob/rust-v0.180.0/codex-rs/core/src/tools/registry.rs#L1382) · [Codex question submission](https://github.com/openai/codex/blob/rust-v0.180.0/codex-rs/tui/src/chatwidget/questions.rs#L279) · [Codex prompt hook](https://github.com/openai/codex/blob/rust-v0.180.0/codex-rs/core/src/hook_runtime.rs#L776)

When hooks supply `tool_use_id`, the session keeps a bounded list of answered calls so a late report cannot reopen one. A permission notice without an ID can share its agent's blocking question wait. If it starts within two seconds of that agent's keyed answer, it is treated as a late notice and does not open a new wait. An answer without an ID clears only an unkeyed blocking question wait for its agent. The forwarder skips prompts, tool inputs and outputs. Question call IDs are held in memory and excluded from logs and displays. Questions, plans and replies are never stored, displayed or logged.

**Updating alert lines.** When an enabled account has older lines and its tool supports question alerts, AI accounts shows one **Update alerts** card for all eligible accounts. It uses the same review and confirmation as **Turn on alerts**. Existing lines can keep sending alerts until the person confirms. The person can see every file, its proposed lines and its copy before writing. Each file is handled on its own, including Codex trust. The card stays as long as eligible accounts still need the update. Codex below 0.180.0 is left out of this update. Restart already-open agent sessions to pick up the new line.

**Trust in Codex.** The confirmation covers adding the lines and asking Codex to trust them. Kivori checks the approved resolved file, hook groups and positions before and after `hooks/list`. The listed entries must match the approved commands, events, positions and any reported handler settings. Kivori asks Codex to upsert only its enabled hooks' pending trust hashes in `hooks.state` through `config/batchWrite`, then lists again. If the groups or listed fields differ, or Codex cannot confirm trust, the page shows the `/hooks` step. Kivori checks that the account still exists and has alerts on before the trust requests. Waiting for Codex to list hooks holds no settings writer lock. The confirmation or the **Check trust again** button asks Codex to trust its own verified lines, including with **Read usage** off. Each attempt has five seconds per account. A usage read gives its optional list at most five seconds of the time left in that read and delivers the usage numbers when the list times out.

**Codex hook positions.** Codex records trust and the off switch by file, event, group index and handler index. Kivori updates handlers in place, including in shared groups with the expected matcher. The preview refuses an incompatible shared matcher and names the file. It also refuses an update when removing a surplus Kivori line, a duplicate or one under an event no longer used, would move a foreign handler. If a foreign handler follows a Kivori handler in the same group, turning off alerts or removing the account is refused so the foreign handler keeps its position and off setting. Each refusal names the file and asks the person to move their hook to a new group at the end of the same event, with the same matcher if the old group had one. Codex treats a moved hook as new. A hook the person had switched off can be on again. Check its trust and whether it is on with `/hooks`. An emptied Kivori group is kept when a later group needs to keep its position. Turning alerts on reuses that place when available.

**Offline guards.** `src/ai/receiver.rs` and `src/ai/forwarder.rs` may name a TCP socket; nothing else outside `src/updater/` may, and `tests/offline_smoke.rs` checks that those two can only use 127.0.0.1.

## Consequences

- Looking for accounts and reading usage make the official tool contact its own company. Kivori itself sends nothing, and turning "Read usage" off for an account stops its reads.
- Claude Code documents its usage report as experimental. A change shows as "not understood", never as a guess.
- Known limits:
  - A question written as ordinary text looks like finished work. The question hook applies when the agent uses its interactive question tool.
  - No hook reports an approval, so "needs you" stays until the approved tool has finished.
  - Kivori uses the subagent ID when Claude Code or Codex supplies it. In Codex 0.180.0, the two question tools are limited to the root thread. Several ordinary permissions for the same agent are indistinguishable. With question IDs, answers from blocking tools clear individual waits. For an unkeyed permission notice near a keyed answer, Kivori cannot tell whether it is late or belongs to a different call. A real unkeyed notice can be missed inside the two-second window, and a duplicate can reopen the alert outside it. Older forwarders do not distinguish an unkeyed question start from a permission notice. An unkeyed answer cannot identify which keyed wait to clear. [Codex asynchronous tool registration](https://github.com/openai/codex/blob/rust-v0.180.0/codex-rs/core/src/tools/spec_plan.rs#L1649) · [Codex blocking tool restriction](https://github.com/openai/codex/blob/rust-v0.180.0/codex-rs/core/src/tools/handlers/request_user_input.rs#L56)
  - Claude Code reports some prompts, such as a sandbox network prompt, only as a general reminder after about 6 seconds, which names no agent. It is not counted separately while a permission request already waits. Otherwise its alert goes with the next tool the main agent finishes, a new prompt or the end of the turn. A subagent's tool does not clear it, so it can stay until the turn ends.
  - Interrupting the main agent, or a failed turn, keeps the alert of a subagent that waited, because it may still be running. The alert goes when the subagent ends or the whole session finishes, and otherwise after 30 minutes without news. A form or a reminder is treated the same, because it is not known to be the main agent's.
  - Two very rare orders can still mislead. When Kivori first hears of a session through an interrupt, and almost a minute later a form's answer arrives ahead of the form itself, the answer can be forgotten and the alert stays until the next prompt or the 12-hour limit. And a request can be cleared by a report of the same millisecond when more than 32 newer reports came between them.
  - Forms and web pages an MCP server asks for are reported by Claude Code only, after about 6 seconds. An answer clears only the form, never a permission request.
  - Sessions that use another folder are not seen.
  - A search knows only the folders in the table. Another app's folders, folders inside WSL and Orca with its data folder moved have to be added by hand.
  - Kivori cannot tell that two folders hold the same sign-in, so they are two accounts.
  - A signed-in Claude folder without plan limits whose `claude auth status` gives no answer is not added until a later "Look again" hears one.
  - The cost of a read is checked after it, so a search cannot promise to be free. If the note of a possible charge cannot be saved before Kivori closes, a restart allows the folder to be asked once more.
  - A removed `~/.codex` account also keeps Orca's shared folder out.
  - An account that is signed out later stays in the list and says so.
  - `claude -p` ends background hooks when it exits, so a headless run can disappear without "finished".
  - The `Interrupt` hook needs Claude Code 2.1.335. Older versions warn about an unknown event at every start, so Kivori asks `claude --version` (which reads no account; hourly, only with a Claude account) and leaves this one out below that or when the version is unknown. `StopFailure` needs 2.1.78, the oldest version alerts are made for. It is left out only for a version known to be older, and the page then says so. One check runs at a time, and a failed one leaves the version unknown. Other hook changes after a tool upgrade or downgrade still go through the page's update flow. The version is that of the program Kivori finds. A second, older installation can still warn.
  - The last trust result is kept in memory. A fresh usage read can check trust, and the person can ask for a new trust check from AI accounts. A received event only shows that one hook ran.
  - Codex keeps its trust notes after the lines are removed, including when Kivori leaves an empty group to preserve the positions of later groups.
  - Hooks an administrator manages still run during a usage read, and a skill or command an administrator installs as `usage` may still replace the command. The cap and the checks above then apply. The first line of a run names a replacing skill but not a command file, so a run of such a command that never gives a result would be tried again instead of stopped.
  - If stopping an account cannot be saved, Kivori keeps it and saves it when it can. Closing Kivori before that allows one more read.
  - Settings a person keeps for Claude Code, such as a proxy or a helper that supplies a key, are not used for a read.
  - A reading can outlast its window. The window then shows as out of date, and Use next does not offer that account until a current reading arrives, even if its other limits are current.
  - While the computer's time of day is wrong, a usage window can look ended too early or too late, because its reset time is a time of day.
  - A save can still happen after the final comparison and before replacement. The displaced file becomes the copy on Windows and Unix, and disagreement with the bytes that were reviewed is reported. On a disk without hard links a new file is written where it belongs, so another program can see it half-written.
  - On a disk without hard links, when copying the new file fails too, Kivori removes what it wrote. If another program is saving the same file at that moment and has just emptied it, that save can be lost.
  - Closing a session that is working removes it without a "finished" alert.
- Each hook event starts Kivori's program once. The times measured on Windows are in [architecture.md](../architecture.md#ai-accounts-and-agent-alerts-adr-0020).
- Lines name the program's full path. After Kivori moves, the accounts page says they are out of date and offers to update them.

## Alternatives considered

- Editing Codex's `config.toml` to record the trust: rejected, Codex writes its own settings.
- Trusting every hook Codex lists: rejected, only Kivori's own lines are Kivori's to trust.
- Searching the disk for settings folders: rejected, it looks at far more than needed.
- Opening a credential file to learn whether a folder is signed in: rejected, Kivori never reads one.
- Searching when the app starts: rejected, people without this device would see new activity.
- The time of day for everything: rejected. When a computer's time was put back 8 hours, reads stopped, old numbers counted as current and new events were dropped.
- Reading the tools' credential files and calling the vendors' services: rejected, it collects sign-ins.
- A rule for each kind of late report: rejected, every pair needed its own and some orders still gave different states.
- HTTP hooks: rejected, Codex runs command hooks and MCP tools only, and one command forwarder serves both.
- Named pipes or Unix sockets: they would leave the offline guards unchanged, but need separate code for Windows. Loopback TCP with a token is one standard-library path for all systems.
- Reading the tools' session transcripts for events: rejected, they hold prompts and replies.
- Relying on Orca or another helper app: rejected, Kivori must work by itself.
