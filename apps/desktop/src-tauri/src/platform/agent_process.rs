//! Local observations of the program hosting an agent session.

use crate::ai::model::Provider;
use crate::ai::wire::{AgentOrigin, ProcessIdentity};

pub fn identify(provider: Provider, origin: Option<&AgentOrigin>) -> Option<ProcessIdentity> {
    #[cfg(windows)]
    return super::windows::agent_window::session_process(provider, origin?);
    #[cfg(not(windows))]
    {
        let _ = (provider, origin);
        None
    }
}

/// Whether the report came from a hook that `gone` ran, whether it is still running or has ended.
pub fn relayed_by(origin: &AgentOrigin, gone: ProcessIdentity) -> bool {
    #[cfg(windows)]
    return super::windows::agent_window::relayed_by(origin, gone);
    #[cfg(not(windows))]
    {
        let _ = (origin, gone);
        false
    }
}

pub fn exited(process: ProcessIdentity) -> Option<bool> {
    #[cfg(windows)]
    return super::windows::agent_window::process_exited(process);
    #[cfg(not(windows))]
    {
        let _ = process;
        None
    }
}

pub fn awake_ms() -> Option<u64> {
    #[cfg(windows)]
    return super::windows::agent_window::awake_ms();
    #[cfg(not(windows))]
    None
}
