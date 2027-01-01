//! The AI accounts commands (contracts in `lib/ipc/types.ts`). Errors are fixed codes the webview
//! translates. None carries a file's contents. Refusals can name the settings file and, when
//! a replacement overlapped another save or could not be restored, the backup.

use tauri::State;

use crate::ai::service::{
    AccountChange, AiService, HookPreviewDto, NewAccount, Snapshot, TestAlertResult,
};
use crate::ai::store::AccountError;

fn code(error: AccountError) -> String {
    error.code().to_string()
}

#[tauri::command]
pub fn get_ai_snapshot(ai: State<'_, AiService>) -> Snapshot {
    ai.snapshot()
}

#[tauri::command]
pub fn search_ai_accounts(ai: State<'_, AiService>, again: bool) -> Snapshot {
    ai.search(again)
}

#[tauri::command]
pub fn add_ai_account(ai: State<'_, AiService>, account: NewAccount) -> Result<Snapshot, String> {
    ai.add(&account).map_err(code)
}

#[tauri::command(async)]
pub fn update_ai_account(
    ai: State<'_, AiService>,
    change: AccountChange,
) -> Result<Snapshot, String> {
    ai.update(&change).map_err(code)
}

#[tauri::command(async)]
pub fn remove_ai_account(
    ai: State<'_, AiService>,
    id: String,
    keep_lines: bool,
) -> Result<Snapshot, String> {
    ai.remove(&id, keep_lines)
}

#[tauri::command]
pub fn refresh_ai_usage(ai: State<'_, AiService>, id: String) -> Result<Snapshot, String> {
    ai.refresh(&id).map_err(code)
}

#[tauri::command]
pub async fn test_ai_alert(
    ai: State<'_, AiService>,
    id: String,
) -> Result<TestAlertResult, String> {
    let ai = ai.inner().clone();
    tauri::async_runtime::spawn_blocking(move || ai.test_alert(&id))
        .await
        .map_err(|_| "testAlertFailed".to_string())
}

#[tauri::command]
pub fn preview_ai_hooks(ai: State<'_, AiService>, id: String) -> Result<HookPreviewDto, String> {
    ai.preview_hooks(&id)
}

// Off the window's thread: trusting the lines starts the tool.
#[tauri::command(async)]
pub fn install_ai_hooks(
    ai: State<'_, AiService>,
    id: String,
    fingerprint: String,
    updating: Option<bool>,
) -> Result<Snapshot, String> {
    ai.install_hooks(&id, &fingerprint, updating.unwrap_or_default())
}

#[tauri::command(async)]
pub fn remove_ai_hooks(ai: State<'_, AiService>, id: String) -> Result<Snapshot, String> {
    ai.remove_hooks(&id)
}

#[tauri::command(async)]
pub fn retry_ai_hook_trust(ai: State<'_, AiService>, id: String) -> Result<Snapshot, String> {
    ai.retry_hook_trust(&id)
}
