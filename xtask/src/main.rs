//! `cargo xtask check` is the one command that people, agents, and CI run.

mod licenses;
mod release;
mod repo;
mod rules;
mod words;

use std::process::{Command, ExitCode};

const USAGE: &str = "usage:
  cargo xtask check                                 everything CI checks
  cargo xtask rules                                 only the rules of this repository
  cargo xtask sources                               look up where the words in terms.tsv come from
  cargo xtask licenses <target> <file>              the licenses of everything in the package
  cargo xtask new-key <file for the secret key>     once, before the first version with updates
  cargo xtask check-key                             whether the secrets for signing work
  cargo xtask announce <version> <package>          sign a version with those secrets";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let result = match args.as_slice() {
        ["check"] => cargo_checks().and_then(|()| rule_checks()),
        ["rules"] => rule_checks(),
        ["sources"] => words::check_sources(),
        ["new-key", secret] => release::new_key(secret),
        ["licenses", target, to] => licenses::write(target, to),
        ["check-key"] => release::check_key(),
        ["announce", version, package] => release::announce(version, package),
        _ => Err(USAGE.into()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}

fn cargo_checks() -> Result<(), String> {
    run(&["fmt", "--all", "--check"])?;
    run(&[
        "clippy",
        "--workspace",
        "--all-targets",
        "--",
        "-D",
        "warnings",
    ])?;
    run(&["test", "--workspace", "--quiet"])
}

fn run(args: &[&str]) -> Result<(), String> {
    eprintln!("$ cargo {}", args.join(" "));
    let status = Command::new("cargo")
        .args(args)
        .status()
        .map_err(|e| format!("could not start cargo: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("failed: cargo {}", args.join(" ")))
    }
}

fn rule_checks() -> Result<(), String> {
    let repo = repo::Repo::load()?;
    let problems = rules::check_all(&repo);
    if problems.is_empty() {
        eprintln!("rules: {} checked, no problems", rules::RULES.len());
        Ok(())
    } else {
        Err(problems.join("\n"))
    }
}
