use crate::repo::{Repo, TextFile};
use crate::words;

pub struct Rule {
    pub name: &'static str,
    check: fn(&Repo) -> Vec<String>,
}

pub const RULES: &[Rule] = &[
    Rule {
        name: "layers",
        check: layers,
    },
    Rule {
        name: "never-changes-sound-settings",
        check: never_changes_sound_settings,
    },
    Rule {
        name: "safe-to-publish",
        check: safe_to_publish,
    },
    Rule {
        name: "one-look",
        check: one_look,
    },
    Rule {
        name: "one-name",
        check: one_name,
    },
    Rule {
        name: "words-live-in-one-file",
        check: words::words_live_in_one_file,
    },
    Rule {
        name: "words-are-real",
        check: words::words_are_real,
    },
    Rule {
        name: "rule-table",
        check: rule_table,
    },
];

pub fn check_all(repo: &Repo) -> Vec<String> {
    RULES
        .iter()
        .flat_map(|rule| {
            (rule.check)(repo)
                .into_iter()
                .map(move |problem| format!("[{}] {problem}", rule.name))
        })
        .collect()
}

/// The only dependencies each crate may name.
const LAYERS: &[(&str, &[&str])] = &[
    ("recorder-words", &[]),
    (
        "recorder-core",
        &["recorder-words", "flac-codec", "hound", "thiserror"],
    ),
    (
        "recorder-capture",
        &[
            "recorder-core",
            "recorder-words",
            "wasapi",
            "windows",
            "windows-core",
        ],
    ),
    (
        "recorder-system",
        &[
            "recorder-words",
            "fs4",
            "global-hotkey",
            "rfd",
            "trash",
            "tray-icon",
        ],
    ),
    (
        "recorder-online",
        &[
            "recorder-words",
            "minisign",
            "minisign-verify",
            "semver",
            "sha2",
            "thiserror",
            "ureq",
            "zip",
        ],
    ),
    ("recorder-cli", &["recorder-core", "recorder-capture"]),
    (
        "recorder-transcriber",
        &[
            "recorder-core",
            "recorder-capture",
            "recorder-words",
            "sherpa-onnx",
            "transcribe-cpp",
        ],
    ),
    (
        "recorder-app",
        &[
            "recorder-core",
            "recorder-capture",
            "recorder-online",
            "recorder-system",
            "recorder-words",
            "chrono",
            "dirs",
            "eframe",
            "egui_kittest",
            "serde",
            "serde_json",
            "winit",
            "winresource",
        ],
    ),
    (
        "xtask",
        &[
            "minisign",
            "recorder-online",
            "recorder-words",
            "serde_json",
            "sha2",
        ],
    ),
];

fn layers(repo: &Repo) -> Vec<String> {
    repo.crates
        .iter()
        .flat_map(|krate| {
            let allowed = LAYERS
                .iter()
                .find(|(name, _)| *name == krate.name)
                .map(|(_, allowed)| *allowed)
                .unwrap_or_default();
            krate
                .dependencies
                .iter()
                .filter(|dependency| !allowed.contains(&dependency.as_str()))
                .map(|dependency| {
                    format!(
                        "{} may not depend on {dependency}. Sound card code belongs in \
                         recorder-capture, the rest of Windows in recorder-system, the network in recorder-online, screen code in recorder-app, everything testable in \
                         recorder-core. A real new need goes in LAYERS in xtask/src/rules.rs.",
                        krate.name
                    )
                })
                .collect::<Vec<_>>()
        })
        .collect()
}

/// Names from the Windows audio API that change a setting, or that silence other apps.
const FORBIDDEN_SOUND_CALLS: &[&str] = &[
    "PolicyConfig",
    "SetDefaultEndpoint",
    "SetMasterVolume",
    "SetChannelVolume",
    "SetMute",
    "set_ducking_preference",
    "PollingExclusive",
    "EventsExclusive",
    "ShareMode::Exclusive",
];

fn never_changes_sound_settings(repo: &Repo) -> Vec<String> {
    repo.files
        .iter()
        .filter(|file| file.path.starts_with("crates/") && file.path.ends_with(".rs"))
        .flat_map(|file| {
            FORBIDDEN_SOUND_CALLS
                .iter()
                .filter(|call| file.text.contains(**call))
                .map(|call| {
                    format!(
                        "{} uses {call}. Recording must work without changing the user's sound \
                         devices. Open a shared-mode stream as recorder_capture does.",
                        file.path
                    )
                })
                .collect::<Vec<_>>()
        })
        .collect()
}

const PUBLIC_HOSTS: &[&str] = &[
    "github.com",
    "huggingface.co",
    "learn.microsoft.com",
    "docs.rs",
    "crates.io",
    "index.crates.io",
    "www.rust-lang.org",
    "cmake.org",
    "vulkan.lunarg.com",
    "www.w3.org",
    "rustup.rs",
];
const PUBLIC_EMAILS: &[&str] = &[
    "@users.noreply.github.com",
    "noreply@anthropic.com",
    "noreply@github.com",
];

fn safe_to_publish(repo: &Repo) -> Vec<String> {
    // The licenses of others are full of addresses and must stay as they are.
    let ours = |file: &&TextFile| !file.path.starts_with("docs/licenses/");
    let in_files = repo.files.iter().filter(ours).flat_map(|file| {
        let hosts = hosts(&file.text)
            .into_iter()
            .filter(|host| !PUBLIC_HOSTS.contains(&host.as_str()))
            .map(|host| {
                format!(
                    "{} links to {host}. This repository is public. If the host is public too, \
                     add it to PUBLIC_HOSTS in xtask/src/rules.rs.",
                    file.path
                )
            });
        let emails = private_emails(&emails(&file.text))
            .into_iter()
            .map(|email| format!("{} contains the address {email}. Remove it.", file.path));
        hosts.chain(emails).collect::<Vec<_>>()
    });
    let in_commits = private_emails(&repo.commit_emails)
        .into_iter()
        .map(|email| {
            format!("a commit carries the address {email}. Commit with a GitHub noreply address.")
        });
    in_files.chain(in_commits).collect()
}

fn private_emails(emails: &[String]) -> Vec<String> {
    emails
        .iter()
        .filter(|email| !PUBLIC_EMAILS.iter().any(|ok| email.ends_with(ok)))
        .cloned()
        .collect()
}

fn hosts(text: &str) -> Vec<String> {
    text.split("://")
        .skip(1)
        .map(|rest| {
            rest.chars()
                .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-'))
                .collect::<String>()
        })
        .filter(|host| host.contains('.'))
        .collect()
}

pub fn emails(text: &str) -> Vec<String> {
    text.split(|c: char| c.is_whitespace() || "<>()[]{}\"'`,;|".contains(c))
        .filter(|word| {
            word.split_once('@').is_some_and(|(user, domain)| {
                !user.is_empty()
                    && domain
                        .rsplit_once('.')
                        .is_some_and(|(_, top)| top.chars().all(|c| c.is_ascii_alphabetic()))
            })
        })
        .map(str::to_owned)
        .collect()
}

const LOOK_FILE: &str = "crates/app/src/look.rs";

fn one_look(repo: &Repo) -> Vec<String> {
    repo.files
        .iter()
        .filter(|file| file.path.starts_with("crates/app/") && file.path != LOOK_FILE)
        .flat_map(|file| {
            ["Color32::", "FontId::", "hex_color!"]
                .iter()
                .filter(|call| file.text.contains(**call))
                .map(|call| {
                    format!(
                        "{} makes its own {call}. Name the color or the font in {LOOK_FILE} \
                         and use it from there.",
                        file.path
                    )
                })
                .collect::<Vec<_>>()
        })
        .collect()
}

const NAME_FILE: &str = "crates/app/Cargo.toml";
/// They stay as they were when the version came out, whatever the app is called later.
const RELEASE_NOTES: &str = "docs/releases/";

/// Renaming the app is one line in `NAME_FILE`, and then this lists what README.md still says.
fn one_name(repo: &Repo) -> Vec<String> {
    let name = repo
        .files
        .iter()
        .find(|file| file.path == NAME_FILE)
        .and_then(|file| file.text.split_once("[[bin]]\nname = \""))
        .and_then(|(_, rest)| rest.split('"').next());
    let Some(name) = name else {
        return vec![format!("{NAME_FILE} has no [[bin]] name.")];
    };
    let readme = repo.files.iter().filter(|file| file.path == "README.md");
    let stale = readme.flat_map(|file| {
        let title = file.text.lines().next().and_then(|l| l.strip_prefix("# "));
        let programs = file.text.split(['`', ' ', '\n']);
        programs
            .filter_map(|word| word.strip_suffix(".exe"))
            .chain(title)
            .filter(|word| *word != name)
            .map(|word| format!("README.md says {word}, but the app is called {name}."))
            .collect::<Vec<_>>()
    });
    let copies = repo
        .files
        .iter()
        .filter(|file| ![NAME_FILE, "README.md"].contains(&file.path.as_str()))
        .filter(|file| !file.path.starts_with(RELEASE_NOTES))
        .filter(|file| file.path.contains(name) || file.text.contains(name))
        .map(|file| {
            format!(
                "{} spells out {name}. The name lives in {NAME_FILE}. Code uses places::APP, \
                 and other text says \"the app\".",
                file.path
            )
        });
    stale.chain(copies).collect()
}

/// Every row of the table in AGENTS.md must name a check that exists.
fn rule_table(repo: &Repo) -> Vec<String> {
    let Some(agents) = repo.files.iter().find(|file| file.path == "AGENTS.md") else {
        return vec!["AGENTS.md is missing.".into()];
    };
    let exists =
        |reference: &str| match reference.split_once(':') {
            Some(("rule", name)) => RULES.iter().any(|rule| rule.name == name),
            Some(("test", name)) => repo.files.iter().any(|file| {
                file.path.ends_with(".rs") && file.text.contains(&format!("fn {name}()"))
            }),
            Some(("lint", name)) => repo.files.iter().any(|file| {
                file.path == "Cargo.toml" && file.text.contains(&format!("\n{name} = "))
            }),
            Some(("type", name)) => repo.files.iter().any(|file| {
                file.path.ends_with(".rs")
                    && ["struct", "enum", "trait"]
                        .iter()
                        .any(|kind| file.text.contains(&format!("pub {kind} {name}")))
            }),
            _ => false,
        };
    agents
        .text
        .lines()
        .zip(agents.text.lines().skip(1).chain([""]))
        // Neither the header, which is the line above the dashes, nor the dashes.
        .filter(|(line, next)| {
            line.starts_with("| ") && !line.starts_with("| ---") && !next.starts_with("| ---")
        })
        .flat_map(|(line, _)| {
            let references: Vec<&str> = line.split('`').skip(1).step_by(2).collect();
            if references.is_empty() {
                return vec![format!("AGENTS.md: no check is named in `{line}`.")];
            }
            references
                .into_iter()
                .filter(|reference| !exists(reference))
                .map(|reference| {
                    format!(
                        "AGENTS.md names `{reference}`, which does not exist. Name a real \
                         rule:, test:, lint:, or type:, or drop the row."
                    )
                })
                .collect()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::repo::Crate;

    fn file(path: &str, text: &str) -> Repo {
        Repo {
            files: vec![TextFile {
                path: path.into(),
                text: text.into(),
            }],
            ..Repo::default()
        }
    }

    fn krate(name: &str, dependency: &str) -> Repo {
        Repo {
            crates: vec![Crate {
                name: name.into(),
                dependencies: vec![dependency.into()],
            }],
            ..Repo::default()
        }
    }

    #[test]
    fn the_sound_card_library_stays_in_the_capture_crate() {
        assert_eq!(layers(&krate("recorder-core", "wasapi")).len(), 1);
        assert_eq!(layers(&krate("recorder-app", "wasapi")).len(), 1);
        assert_eq!(layers(&krate("a-new-crate", "hound")).len(), 1);
        assert!(layers(&krate("recorder-capture", "wasapi")).is_empty());
    }

    #[test]
    fn code_that_changes_sound_settings_is_refused() {
        let bad = file("crates/capture/src/x.rs", "policy.SetDefaultEndpoint(id)");
        assert_eq!(never_changes_sound_settings(&bad).len(), 1);
        let good = file("crates/capture/src/x.rs", "StreamMode::EventsShared");
        assert!(never_changes_sound_settings(&good).is_empty());
    }

    #[test]
    fn private_links_and_addresses_are_refused() {
        let link = ["see https:", "//tracker.example.co.jp/view/1"].concat();
        assert_eq!(safe_to_publish(&file("README.md", &link)).len(), 1);
        let address = ["by someone", "example.co.jp"].join("@");
        assert_eq!(safe_to_publish(&file("README.md", &address)).len(), 1);
        let commit = Repo {
            commit_emails: vec![["someone", "example.co.jp"].join("@")],
            ..Repo::default()
        };
        assert_eq!(safe_to_publish(&commit).len(), 1);
        let good = "https://github.com/a/b 1+b@users.noreply.github.com";
        assert!(safe_to_publish(&file("README.md", good)).is_empty());
    }

    #[test]
    fn colors_and_fonts_come_from_one_file() {
        let color = "let red = Color32::RED;";
        assert_eq!(one_look(&file("crates/app/src/window.rs", color)).len(), 1);
        assert!(one_look(&file(LOOK_FILE, color)).is_empty());
    }

    #[test]
    fn the_name_of_the_app_is_written_once() {
        let repo = |readme: &str, other: &str| {
            let mut repo = file(NAME_FILE, "[[bin]]\nname = \"hibiki\"\n");
            repo.files.extend(file("README.md", readme).files);
            repo.files.extend(file("docs/design.md", other).files);
            repo.files
                .extend(file("docs/releases/0.1.0.md", "hibiki").files);
            repo
        };
        assert!(one_name(&repo("# hibiki\nOpen `hibiki.exe --demo`", "the app")).is_empty());
        assert_eq!(one_name(&repo("# old\nOpen `old.exe`", "the app")).len(), 2);
        assert_eq!(one_name(&repo("# hibiki", "hibiki is here")).len(), 1);
    }

    #[test]
    fn a_table_row_must_name_a_check_that_exists() {
        let table = |cell: &str| format!("| a | b |\n| --- | --- |\n| x | {cell} |\n");
        assert_eq!(
            rule_table(&file("AGENTS.md", &table("be careful"))).len(),
            1
        );
        assert_eq!(
            rule_table(&file("AGENTS.md", &table("`rule:gone`"))).len(),
            1
        );
        assert!(rule_table(&file("AGENTS.md", &table("`rule:layers`"))).is_empty());
    }
}
