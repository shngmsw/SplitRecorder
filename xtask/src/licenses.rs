//! Collects the licenses of everything that ends up in the package, as most of them ask for.

use std::collections::BTreeMap;
use std::path::Path;
use std::process::Command;

const SHIPPED: [&str; 2] = ["recorder-app", "recorder-transcriber"];

/// Files that come with no crate, and the folder with their licenses.
const LIBRARIES: &str = "docs/licenses";

/// Writes one text with every license once, below the names of all it is for.
pub fn write(target: &str, to: &str) -> Result<(), String> {
    let mut texts: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut without = Vec::new();
    for (name, license, folder) in crates(target)? {
        let files = license_files(Path::new(&folder))?;
        if files.is_empty() {
            without.push(format!("{name} ({license})"));
        }
        for text in files {
            texts.entry(text).or_default().push(name.clone());
        }
    }
    let folder = std::fs::read_dir(LIBRARIES).map_err(|error| error.to_string())?;
    for entry in folder.flatten() {
        let text = std::fs::read_to_string(entry.path()).map_err(|error| error.to_string())?;
        let name = entry.path().file_stem().unwrap_or_default().to_owned();
        let name = name.to_string_lossy().into_owned();
        texts.entry(text).or_default().push(name);
    }
    let mut out = String::from("This app contains the works of others under these licenses.\n");
    let mut sorted: Vec<_> = texts.into_iter().collect();
    sorted.sort_by(|a, b| a.1.cmp(&b.1));
    for (text, names) in sorted {
        let line = "=".repeat(78);
        out.push_str(&format!(
            "\n{line}\n{}\n{line}\n\n{}\n",
            names.join("\n"),
            text.trim()
        ));
    }
    if !without.is_empty() {
        out.push_str("\nThese name their license without a copy of it:\n");
        out.push_str(&without.join("\n"));
        out.push('\n');
    }
    std::fs::write(to, out).map_err(|error| format!("{to}: {error}"))
}

/// Name with version, license, and folder of every crate that is linked in.
fn crates(target: &str) -> Result<Vec<(String, String, String)>, String> {
    let mut args = vec![
        "tree",
        "--edges=normal",
        "--prefix=none",
        "--no-dedupe",
        "--target",
        target,
    ];
    for package in SHIPPED {
        args.extend(["--package", package]);
    }
    let tree = cargo(&args)?;
    let metadata = cargo(&[
        "metadata",
        "--format-version=1",
        "--filter-platform",
        target,
    ])?;
    let metadata: serde_json::Value =
        serde_json::from_str(&metadata).map_err(|error| error.to_string())?;
    let packages = metadata.get("packages").and_then(|p| p.as_array());
    let text = |package: &serde_json::Value, key: &str| {
        let value = package.get(key).and_then(|value| value.as_str());
        value.unwrap_or_default().to_owned()
    };
    let mut found: Vec<(String, String, String)> = packages
        .into_iter()
        .flatten()
        // Our own have no source.
        .filter(|package| {
            package
                .get("source")
                .is_some_and(|source| !source.is_null())
        })
        .filter_map(|package| {
            let (name, version) = (text(package, "name"), text(package, "version"));
            let shown = format!("{name} v{version}");
            let is_linked = tree.lines().any(|line| {
                line.strip_prefix(&shown)
                    .is_some_and(|rest| rest.is_empty() || rest.starts_with(' '))
            });
            let manifest = text(package, "manifest_path");
            let folder = Path::new(&manifest).parent()?.display().to_string();
            is_linked.then(|| {
                (
                    format!("{name} {version}"),
                    text(package, "license"),
                    folder,
                )
            })
        })
        .collect();
    found.sort();
    Ok(found)
}

fn license_files(folder: &Path) -> Result<Vec<String>, String> {
    let mut found = Vec::new();
    let mut folders = vec![folder.to_owned()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(&folder).map_err(|error| error.to_string())? {
            let path = entry.map_err(|error| error.to_string())?.path();
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            let name = name.to_uppercase();
            if path.is_dir() {
                // Fonts keep their licenses beside them.
                if ["LICENSES", "FONTS"].contains(&name.as_str()) {
                    folders.push(path);
                }
                continue;
            }
            let is_license = [
                "LICENSE",
                "LICENCE",
                "COPYING",
                "NOTICE",
                "UNLICENSE",
                "OFL",
                "UFL",
            ]
            .iter()
            .any(|start| name.starts_with(start));
            if is_license && let Ok(text) = std::fs::read_to_string(&path) {
                found.push(text.replace('\r', ""));
            }
        }
    }
    Ok(found)
}

fn cargo(args: &[&str]) -> Result<String, String> {
    let output = Command::new("cargo").args(args).output();
    let output = output.map_err(|error| error.to_string())?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).into_owned());
    }
    String::from_utf8(output.stdout).map_err(|error| error.to_string())
}
