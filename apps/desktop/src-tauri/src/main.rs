//! Solmarin desktop binary — a thin launcher that runs the library's Tauri runtime.
//!
//! All wiring (AppState, commands, events, window lifecycle, the background device task) lives in the
//! library (`lib.rs` → `run()`), so it stays host-testable; this binary only starts it.

#![cfg_attr(
    all(windows, not(debug_assertions), not(feature = "link-diagnostics")),
    windows_subsystem = "windows"
)]

fn main() {
    let mut args = std::env::args_os().skip(1);
    // An agent's hook runs this program too (ADR-0020). It must leave before any window, tray or
    // single-instance code runs.
    if args.next().is_some_and(|first| {
        use solmarin_desktop::ai::hooks;
        // Lines written under the earlier name may still run this program.
        first == hooks::SUBCOMMAND || first == hooks::legacy_names::SUBCOMMAND
    }) {
        solmarin_desktop::ai::forwarder::run(args);
        return;
    }
    solmarin_desktop::run();
}
