//! Puts the libraries of transcribe.cpp beside the program, where Windows looks for them.

use std::path::Path;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("cargo::rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS")? != "windows" {
        return Ok(());
    }
    let out = std::env::var("OUT_DIR")?;
    // target/release/build/recorder-transcriber-0123456789abcdef/out
    let beside = Path::new(&out).ancestors().nth(3);
    let beside = beside.ok_or("OUT_DIR is not where it always was")?;
    for key in ["RUNTIME_DIR", "MODULE_DIR"] {
        let Ok(folder) = std::env::var(format!("DEP_TRANSCRIBE_CPP_{key}")) else {
            continue;
        };
        for entry in std::fs::read_dir(folder)? {
            let path = entry?.path();
            if let Some(name) = path.file_name()
                && path.extension().is_some_and(|extension| extension == "dll")
            {
                std::fs::copy(&path, beside.join(name))?;
            }
        }
    }
    Ok(())
}
