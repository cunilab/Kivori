//! Pure foreground classification, shared by the Windows, macOS and Linux observers so the
//! protected rules (invariant 9) are unit-tested on every host. The OS backends only gather raw
//! facts.

use std::sync::OnceLock;

use super::Foreground;

/// Solmarin's own bundle identifier (`identifier` in `tauri.conf.json`), lowercase.
const OWN_BUNDLE_ID: &str = "id.cunilab.solmarin";

/// Whether foreground `id` is Solmarin's own window: a user clicking inside Solmarin makes Solmarin the
/// foreground app, which is never an app to build a profile for.
pub fn is_own_app(id: &str) -> bool {
    static EXE: OnceLock<Option<String>> = OnceLock::new();
    let exe = EXE.get_or_init(|| {
        let path = std::env::current_exe().ok()?;
        Some(path.file_name()?.to_str()?.to_lowercase())
    });
    id == OWN_BUNDLE_ID || exe.as_deref() == Some(id)
}

/// Windows executables that are protected surfaces whatever their elevation.
const WINDOWS_PROTECTED: [&str; 4] = [
    "consent.exe",
    "logonui.exe",
    "lockapp.exe",
    "credentialuibroker.exe",
];

/// macOS bundle ids (lowercase) that are protected surfaces.
const MAC_PROTECTED: [&str; 2] = ["com.apple.loginwindow", "com.apple.securityagent"];

/// Linux executables (lowercase file names) that are protected surfaces: privilege prompts and
/// secret-entry dialogs. `pinentry*` is matched by prefix, see [`classify_linux`].
const LINUX_PROTECTED: [&str; 5] = [
    "polkit-gnome-authentication-agent-1",
    "polkit-kde-authentication-agent-1",
    "polkit-mate-authentication-agent-1",
    "lxqt-policykit-agent",
    "gcr-prompter",
];

/// No foreground window. `input_desktop` is the input desktop's name, `None` when it can't be
/// opened (which is itself what the secure desktop looks like from a normal process).
pub fn classify_windows_no_window(input_desktop: Option<&str>) -> Foreground {
    match input_desktop {
        Some(name) if name.eq_ignore_ascii_case("default") => Foreground::Unknown,
        _ => Foreground::Protected,
    }
}

/// A foreground window owned by the process at `image_path` (full Win32 path or bare file name).
/// `elevated` is `None` when the process token couldn't be queried.
pub fn classify_windows(
    image_path: &str,
    elevated: Option<bool>,
    self_elevated: bool,
) -> Foreground {
    let file = image_path.rsplit(['\\', '/']).next().unwrap_or_default();
    if file.is_empty() {
        return Foreground::Unknown;
    }
    let id = file.to_lowercase();
    if WINDOWS_PROTECTED.contains(&id.as_str()) {
        return Foreground::Protected;
    }
    match elevated {
        None => Foreground::Unknown,
        Some(true) if !self_elevated => Foreground::Protected,
        Some(_) => {
            let name = file
                .rsplit_once('.')
                .map_or(file, |(stem, _)| stem)
                .to_string();
            Foreground::App { id, name }
        }
    }
}

/// macOS frontmost app. A locked screen wins over whatever app is still nominally frontmost.
pub fn classify_mac(bundle_id: Option<&str>, name: Option<&str>, locked: bool) -> Foreground {
    if locked {
        return Foreground::Protected;
    }
    let Some(bundle) = bundle_id.filter(|b| !b.is_empty()) else {
        return Foreground::Unknown;
    };
    let id = bundle.to_lowercase();
    if MAC_PROTECTED.contains(&id.as_str()) {
        return Foreground::Protected;
    }
    let name = name.filter(|n| !n.is_empty()).unwrap_or(bundle).to_string();
    Foreground::App { id, name }
}

/// Linux focused window owned by the process whose executable is `exe` (a file name or path).
/// The id is the lowercase executable file name, the same key per-app volume matches on, and the
/// name is that file name too. A locked screen wins over whatever window is still nominally
/// focused. No executable (an unreadable or exited process) is unknown, never a guess.
pub fn classify_linux(exe: Option<&str>, locked: bool) -> Foreground {
    if locked {
        return Foreground::Protected;
    }
    let file = exe
        .and_then(|exe| exe.rsplit('/').next())
        .map(str::trim)
        .filter(|file| !file.is_empty());
    let Some(file) = file else {
        return Foreground::Unknown;
    };
    let id = file.to_lowercase();
    if LINUX_PROTECTED.contains(&id.as_str()) || id.starts_with("pinentry") {
        return Foreground::Protected;
    }
    Foreground::App {
        id,
        name: file.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(id: &str, name: &str) -> Foreground {
        Foreground::App {
            id: id.into(),
            name: name.into(),
        }
    }

    #[test]
    fn windows_no_window_is_protected_off_the_default_desktop() {
        assert_eq!(
            classify_windows_no_window(Some("Default")),
            Foreground::Unknown
        );
        assert_eq!(
            classify_windows_no_window(Some("Winlogon")),
            Foreground::Protected
        );
        assert_eq!(classify_windows_no_window(None), Foreground::Protected);
    }

    #[test]
    fn windows_app_id_is_lowercase_file_name_and_name_is_stem() {
        let path = r"C:\Users\a\AppData\Local\Programs\Microsoft VS Code\Code.exe";
        assert_eq!(
            classify_windows(path, Some(false), false),
            app("code.exe", "Code")
        );
        assert_eq!(
            classify_windows("chrome.exe", Some(false), false),
            app("chrome.exe", "chrome")
        );
    }

    #[test]
    fn windows_protected_executables_win_even_unqueryable() {
        for exe in [
            r"C:\Windows\System32\consent.exe",
            r"C:\Windows\System32\LogonUI.exe",
            r"C:\Windows\SystemApps\Microsoft.LockApp_cw5n1h2txyewy\LockApp.exe",
            r"C:\Windows\System32\CredentialUIBroker.exe",
        ] {
            assert_eq!(
                classify_windows(exe, None, false),
                Foreground::Protected,
                "{exe}"
            );
            assert_eq!(
                classify_windows(exe, Some(false), true),
                Foreground::Protected,
                "{exe}"
            );
        }
    }

    #[test]
    fn windows_elevated_foreground_is_protected_only_when_solmarin_is_not() {
        let exe = r"C:\Windows\regedit.exe";
        assert_eq!(
            classify_windows(exe, Some(true), false),
            Foreground::Protected
        );
        assert_eq!(
            classify_windows(exe, Some(true), true),
            app("regedit.exe", "regedit")
        );
    }

    #[test]
    fn windows_unqueryable_or_empty_is_unknown_not_a_guess() {
        assert_eq!(
            classify_windows(r"C:\x\notepad.exe", None, false),
            Foreground::Unknown
        );
        assert_eq!(
            classify_windows("", Some(false), false),
            Foreground::Unknown
        );
        assert_eq!(
            classify_windows(r"C:\dir\", Some(false), false),
            Foreground::Unknown
        );
    }

    #[test]
    fn mac_app_id_is_lowercase_bundle_id() {
        assert_eq!(
            classify_mac(Some("com.microsoft.VSCode"), Some("Code"), false),
            app("com.microsoft.vscode", "Code")
        );
        assert_eq!(
            classify_mac(Some("com.google.Chrome"), None, false),
            app("com.google.chrome", "com.google.Chrome")
        );
    }

    #[test]
    fn mac_protected_bundles_and_lock_screen() {
        assert_eq!(
            classify_mac(Some("com.apple.loginwindow"), None, false),
            Foreground::Protected
        );
        assert_eq!(
            classify_mac(
                Some("com.apple.SecurityAgent"),
                Some("SecurityAgent"),
                false
            ),
            Foreground::Protected
        );
        assert_eq!(
            classify_mac(Some("com.google.Chrome"), Some("Chrome"), true),
            Foreground::Protected
        );
        assert_eq!(classify_mac(None, None, true), Foreground::Protected);
    }

    #[test]
    fn mac_no_frontmost_app_is_unknown() {
        assert_eq!(classify_mac(None, None, false), Foreground::Unknown);
        assert_eq!(
            classify_mac(Some(""), Some("x"), false),
            Foreground::Unknown
        );
    }

    #[test]
    fn linux_app_id_is_the_lowercase_executable_name() {
        assert_eq!(
            classify_linux(Some("/usr/share/code/Code"), false),
            app("code", "Code")
        );
        assert_eq!(
            classify_linux(Some("firefox"), false),
            app("firefox", "firefox")
        );
    }

    #[test]
    fn linux_privilege_prompts_and_a_locked_screen_are_protected() {
        for exe in [
            "/usr/libexec/polkit-gnome-authentication-agent-1",
            "/usr/libexec/gcr-prompter",
            "/usr/bin/pinentry-gnome3",
            "pinentry",
        ] {
            assert_eq!(
                classify_linux(Some(exe), false),
                Foreground::Protected,
                "{exe}"
            );
        }
        assert_eq!(
            classify_linux(Some("firefox"), true),
            Foreground::Protected,
            "the lock screen wins over a stale focus"
        );
        assert_eq!(classify_linux(None, true), Foreground::Protected);
    }

    #[test]
    fn linux_no_executable_is_unknown_not_a_guess() {
        assert_eq!(classify_linux(None, false), Foreground::Unknown);
        assert_eq!(classify_linux(Some(""), false), Foreground::Unknown);
        assert_eq!(
            classify_linux(Some("/usr/bin/"), false),
            Foreground::Unknown
        );
    }
}
