use std::path::Path;
use std::process::Command;

/// What the rules look at. Tests build one by hand, `load` reads the real checkout.
#[derive(Default)]
pub struct Repo {
    pub files: Vec<TextFile>,
    pub crates: Vec<Crate>,
    pub commit_emails: Vec<String>,
}

pub struct TextFile {
    pub path: String,
    pub text: String,
}

pub struct Crate {
    pub name: String,
    pub dependencies: Vec<String>,
}

impl Repo {
    pub fn load() -> Result<Self, String> {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .ok_or("xtask has no parent folder")?;
        let listed = output(
            root,
            "git",
            &["ls-files", "-co", "--exclude-standard", "-z"],
        )?;
        let files = listed
            .split('\0')
            .filter(|path| !path.is_empty())
            .filter_map(|path| {
                let text = std::fs::read_to_string(root.join(path)).ok()?;
                Some(TextFile {
                    path: path.to_owned(),
                    text,
                })
            })
            .collect();
        let log = output(root, "git", &["log", "--format=%ae%n%ce%n%b"]).unwrap_or_default();
        Ok(Self {
            files,
            crates: crates(&output(
                root,
                "cargo",
                &["metadata", "--no-deps", "--format-version=1"],
            )?)?,
            commit_emails: crate::rules::emails(&log),
        })
    }
}

fn crates(metadata: &str) -> Result<Vec<Crate>, String> {
    let json: serde_json::Value =
        serde_json::from_str(metadata).map_err(|e| format!("cargo metadata: {e}"))?;
    let text = |value: &serde_json::Value, key: &str| {
        value
            .get(key)
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_owned()
    };
    let list = |value: &serde_json::Value, key: &str| {
        value
            .get(key)
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default()
    };
    Ok(list(&json, "packages")
        .iter()
        .map(|package| Crate {
            name: text(package, "name"),
            dependencies: list(package, "dependencies")
                .iter()
                .map(|d| text(d, "name"))
                .collect(),
        })
        .collect())
}

fn output(root: &Path, program: &str, args: &[&str]) -> Result<String, String> {
    let output = Command::new(program)
        .args(args)
        .current_dir(root)
        .output()
        .map_err(|e| format!("could not start {program}: {e}"))?;
    if !output.status.success() {
        return Err(format!("{program} {} failed", args.join(" ")));
    }
    String::from_utf8(output.stdout).map_err(|e| format!("{program}: {e}"))
}
