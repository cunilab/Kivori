//! The tool folders Solmarin checks. Discovery uses a short list of default and configured paths.
//! The official Claude Code, Codex and Copilot programs confirm their own sign-ins.

use std::path::{Path, PathBuf};

use super::model::Provider;
use super::store::{default_folder, identity};

/// What a search looks at apart from the home folder. Empty, it looks at the default folders only.
#[derive(Debug, Clone, Default)]
pub struct Around {
    /// `CLAUDE_CONFIG_DIR` as Solmarin got it.
    pub claude_env: Option<PathBuf>,
    /// `CODEX_HOME` as Solmarin got it.
    pub codex_env: Option<PathBuf>,
    /// `COPILOT_HOME` as Solmarin got it.
    pub copilot_env: Option<PathBuf>,
    pub opencode_config: Option<PathBuf>,
    pub xdg_config: Option<PathBuf>,
    pub xdg_data: Option<PathBuf>,
    /// Where apps keep their data: `%APPDATA%`, `~/Library/Application Support` or `~/.config`.
    pub app_data: Option<PathBuf>,
}

impl Around {
    /// Folder overrides inherited by this run of Solmarin and where apps keep their data.
    #[must_use]
    pub fn here(app_data: Option<PathBuf>) -> Self {
        let named = |name| std::env::var_os(name).map(PathBuf::from);
        Self {
            claude_env: named("CLAUDE_CONFIG_DIR"),
            codex_env: named("CODEX_HOME"),
            copilot_env: named("COPILOT_HOME"),
            opencode_config: named("OPENCODE_CONFIG_DIR").filter(|path| path.is_absolute()),
            xdg_config: named("XDG_CONFIG_HOME").filter(|path| path.is_absolute()),
            xdg_data: named("XDG_DATA_HOME").filter(|path| path.is_absolute()),
            app_data,
        }
    }

    pub fn opencode_folder(&self) -> Option<PathBuf> {
        self.opencode_config
            .clone()
            .or_else(|| self.xdg_config.as_ref().map(|path| path.join("opencode")))
    }
}

/// An app that keeps a folder for each sign-in, as `<app data>/<app>/<sign-ins>/<id>/home`.
struct ProfileApp {
    provider: Provider,
    app: &'static str,
    sign_ins: &'static str,
}

/// One row for each place confirmed in the app's own source. Another app is one more row.
const PROFILE_APPS: [ProfileApp; 2] = [
    // Orca, github.com/stablyai/orca: `claude-profile-paths.ts` and `codex-managed-home-path.ts`
    // under `src/main`.
    ProfileApp {
        provider: Provider::Claude,
        app: "orca",
        sign_ins: "claude-profiles",
    },
    ProfileApp {
        provider: Provider::Codex,
        app: "orca",
        sign_ins: "codex-accounts",
    },
];

/// A folder an app fills from the tool's default folder, as `<app data>/<app>/<folder>/home`. It is
/// not one of the places above, but the tool's variable can name it.
struct Copy {
    provider: Provider,
    app: &'static str,
    folder: &'static str,
}

/// Orca's shared Codex home, `getOrcaManagedCodexHomePath` in `codex-home-paths.ts`: it writes the
/// default folder's sign-in into it, or none, and sets `CODEX_HOME` to it in its terminals.
const COPIES: [Copy; 1] = [Copy {
    provider: Provider::Codex,
    app: "orca",
    folder: "codex-runtime-home",
}];

/// A folder that exists and may hold a sign-in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    pub provider: Provider,
    /// `None` = the tool's own default folder.
    pub folder: Option<PathBuf>,
    /// Asked about only when the default folder is not there or is signed out.
    pub copy: bool,
}

fn is_copy(provider: Provider, folder: &Path, around: &Around) -> bool {
    let wanted = identity(folder);
    COPIES
        .iter()
        .filter(|copy| copy.provider == provider)
        .any(|copy| {
            around.app_data.as_ref().is_some_and(|data| {
                identity(&data.join(copy.app).join(copy.folder).join("home")) == wanted
            })
        })
}

/// The folders to ask the tools about: each tool's default folder, the one its variable names, then
/// those of known apps, in the same order every time.
#[must_use]
pub fn candidates(home: &Path, around: &Around) -> Vec<Candidate> {
    let mut found = Vec::new();
    for &provider in Provider::ALL {
        if provider == Provider::OpenCode {
            let folder = around.opencode_folder();
            let config = folder
                .clone()
                .unwrap_or_else(|| default_folder(provider, home));
            let data = around
                .xdg_data
                .clone()
                .unwrap_or_else(|| home.join(".local/share"))
                .join("opencode");
            if config.is_dir() || data.is_dir() {
                found.push(Candidate {
                    provider,
                    folder,
                    copy: false,
                });
            }
            continue;
        }
        if default_folder(provider, home).is_dir() {
            found.push(Candidate {
                provider,
                folder: None,
                copy: false,
            });
        }
        let named = match provider {
            Provider::Claude => &around.claude_env,
            Provider::Codex => &around.codex_env,
            Provider::Copilot => &around.copilot_env,
            Provider::Antigravity | Provider::OpenCode => continue,
        };
        let mut others: Vec<PathBuf> = named.iter().cloned().collect();
        for place in PROFILE_APPS.iter().filter(|p| p.provider == provider) {
            others.extend(
                around
                    .app_data
                    .iter()
                    .flat_map(|data| profiles(data, place)),
            );
        }
        found.extend(
            others
                .into_iter()
                // A relative path would let the working folder choose the account.
                .filter(|folder| folder.is_absolute() && folder.is_dir())
                .map(|folder| Candidate {
                    provider,
                    copy: is_copy(provider, &folder, around),
                    folder: Some(folder),
                }),
        );
    }
    found
}

fn profiles(app_data: &Path, place: &ProfileApp) -> Vec<PathBuf> {
    let root = app_data.join(place.app).join(place.sign_ins);
    let Ok(entries) = std::fs::read_dir(root) else {
        return Vec::new();
    };
    let mut homes: Vec<PathBuf> = entries
        .flatten()
        .map(|entry| entry.path().join("home"))
        .collect();
    homes.sort();
    homes
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(provider: Provider, folder: Option<&Path>) -> Candidate {
        Candidate {
            provider,
            folder: folder.map(Path::to_path_buf),
            copy: false,
        }
    }

    #[test]
    fn nothing_there_is_nothing_to_ask_about() {
        let root = tempfile::tempdir().unwrap();
        let around = Around {
            claude_env: Some(root.path().join("none")),
            codex_env: Some(PathBuf::from(".")),
            app_data: Some(root.path().join("data")),
            ..Around::default()
        };
        assert_eq!(candidates(&root.path().join("home"), &around), []);
        assert_eq!(candidates(root.path(), &Around::default()), []);
    }

    #[test]
    fn opencode_uses_one_config_even_when_multiple_folders_exist() {
        let root = tempfile::tempdir().unwrap();
        let home = root.path().join("home");
        let custom = root.path().join("custom");
        let xdg = root.path().join("xdg");
        let data = root.path().join("data");
        for folder in [
            home.join(".gemini"),
            home.join(".config/opencode"),
            xdg.join("opencode"),
            data.join("opencode"),
            custom.clone(),
        ] {
            std::fs::create_dir_all(folder).unwrap();
        }
        let mut around = Around {
            opencode_config: Some(custom.clone()),
            xdg_config: Some(xdg.clone()),
            xdg_data: Some(data),
            ..Around::default()
        };
        assert_eq!(
            candidates(&home, &around),
            [
                found(Provider::Antigravity, None),
                found(Provider::OpenCode, Some(&custom)),
            ]
        );
        around.opencode_config = None;
        assert_eq!(
            candidates(&home, &around)[1].folder,
            Some(xdg.join("opencode"))
        );
        assert_eq!(candidates(&home, &Around::default())[1].folder, None);
    }

    #[test]
    fn marks_the_copy_the_variable_names_however_it_is_spelled() {
        let root = tempfile::tempdir().unwrap();
        let data = root.path().join("data");
        let copy = data.join("orca").join("codex-runtime-home").join("home");
        std::fs::create_dir_all(&copy).unwrap();
        let mut around = Around {
            claude_env: None,
            codex_env: Some(copy.join(".")),
            app_data: Some(data),
            ..Around::default()
        };
        let home = root.path().join("home");
        let named = candidates(&home, &around);
        assert!(named.len() == 1 && named[0].copy, "{named:?}");
        // Nobody names it, so nobody asks about it.
        around.codex_env = None;
        assert_eq!(candidates(&home, &around), []);
    }

    #[test]
    fn looks_at_the_default_folder_the_named_one_and_the_app_s_profiles_only() {
        let root = tempfile::tempdir().unwrap();
        let (home, data) = (root.path().join("home"), root.path().join("data"));
        let named = root.path().join("named");
        let orca = data.join("orca");
        let claude = orca.join("claude-profiles");
        let codex = orca.join("codex-accounts");
        for folder in [
            home.join(".claude"),
            home.join(".codex"),
            named.clone(),
            claude.join("b").join("home"),
            claude.join("a").join("home"),
            // Not a folder of the list: an account without a home, a copy and another app.
            claude.join("c"),
            codex.join("x").join("home"),
            orca.join("codex-runtime-home").join("home"),
            data.join("other")
                .join("claude-profiles")
                .join("d")
                .join("home"),
        ] {
            std::fs::create_dir_all(folder).unwrap();
        }
        let around = Around {
            claude_env: Some(named.clone()),
            codex_env: None,
            app_data: Some(data),
            ..Around::default()
        };
        assert_eq!(
            candidates(&home, &around),
            [
                found(Provider::Claude, None),
                found(Provider::Claude, Some(&named)),
                found(Provider::Claude, Some(&claude.join("a").join("home"))),
                found(Provider::Claude, Some(&claude.join("b").join("home"))),
                found(Provider::Codex, None),
                found(Provider::Codex, Some(&codex.join("x").join("home"))),
            ]
        );
    }

    #[test]
    fn copilots_default_folder_and_the_one_its_variable_names_are_asked_about() {
        let root = tempfile::tempdir().unwrap();
        let home = root.path().join("home");
        let second = root.path().join("second");
        std::fs::create_dir_all(home.join(".copilot")).unwrap();
        std::fs::create_dir_all(&second).unwrap();
        let around = Around {
            copilot_env: Some(second.clone()),
            ..Around::default()
        };
        assert_eq!(
            candidates(&home, &around),
            [
                found(Provider::Copilot, None),
                found(Provider::Copilot, Some(&second))
            ]
        );
    }
}
