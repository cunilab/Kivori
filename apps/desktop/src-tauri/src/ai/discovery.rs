//! Where Claude Code and Codex folders can be on this computer. It is a short fixed list: the disk is
//! never searched and no file in any folder is opened. Only the official program says whether a
//! folder is signed in.

use std::path::{Path, PathBuf};

use super::model::Provider;
use super::store::default_folder;

/// What a search looks at apart from the home folder. Empty, it looks at the default folders only.
#[derive(Debug, Clone, Default)]
pub struct Around {
    /// `CLAUDE_CONFIG_DIR` as Kivori got it.
    pub claude_env: Option<PathBuf>,
    /// `CODEX_HOME` as Kivori got it.
    pub codex_env: Option<PathBuf>,
    /// Where apps keep their data: `%APPDATA%`, `~/Library/Application Support` or `~/.config`.
    pub app_data: Option<PathBuf>,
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
    // under `src/main`. Its `codex-runtime-home` is a copy of another sign-in, so it is not here.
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

/// A folder that exists and may hold a sign-in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    pub provider: Provider,
    /// `None` = the tool's own default folder.
    pub folder: Option<PathBuf>,
}

/// The folders to ask the tools about: each tool's default folder, the one its variable names, then
/// those of known apps, in the same order every time.
#[must_use]
pub fn candidates(home: &Path, around: &Around) -> Vec<Candidate> {
    let mut found = Vec::new();
    for &provider in Provider::ALL {
        if default_folder(provider, home).is_dir() {
            found.push(Candidate {
                provider,
                folder: None,
            });
        }
        let named = match provider {
            Provider::Claude => &around.claude_env,
            Provider::Codex => &around.codex_env,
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
        }
    }

    #[test]
    fn nothing_there_is_nothing_to_ask_about() {
        let root = tempfile::tempdir().unwrap();
        let around = Around {
            claude_env: Some(root.path().join("none")),
            codex_env: Some(PathBuf::from(".")),
            app_data: Some(root.path().join("data")),
        };
        assert_eq!(candidates(&root.path().join("home"), &around), []);
        assert_eq!(candidates(root.path(), &Around::default()), []);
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
}
