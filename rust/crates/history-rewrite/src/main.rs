//! Runs the rewrite of the history of a stopped primary, or a dry run of
//! it. The old data directory keeps its history, and every file is written
//! under the new directory.
use history_rewrite::Result;
use std::{
    path::{Path, PathBuf},
    process::ExitCode,
};

const USAGE: &str = "usage: history-rewrite dry-run <data directory> --root-key-file <path> [--public-origin <origin>]
       history-rewrite run <data directory> --out <new directory> --root-key-file <path> [--public-origin <origin>]

  dry-run  Reads the block log and says what a run changes and why a run is
           refused. It prints no key and no text of a status.
  run      Writes the block log and the state of each tenant in the new form
           to the new directory, which it makes, and checks them against the
           old log. It writes nothing when every step is applied.

For WebAuthn keys supply the existing browser origin, e.g. https://deploy.example.com.

Both open the block log as a primary does, under its lock. Stop the primary
first, or give dry-run a directory that holds a copy of the *.log files and
log.id and master.key of a running primary. Supply the original printed
founding credential in a separate private file.";

fn dry_run(source: &Path, origin: Option<&str>, root: &Path) -> Result<bool> {
    let plans = history_rewrite::dry_run(source, origin, root)?;
    for plan in &plans {
        print!("{plan}");
    }
    Ok(plans.iter().all(|plan| plan.refusals().is_empty()))
}

fn run(source: &Path, out: &Path, origin: Option<&str>, root: &Path) -> Result<()> {
    let Some(_) = history_rewrite::run(source, out, origin, root)? else {
        println!("every step is applied, and nothing is written");
        return Ok(());
    };
    print!("{}", std::fs::read_to_string(out.join("rewrite.txt"))?);
    println!("checked: {}", out.display());
    Ok(())
}

fn execute() -> Result<bool> {
    let mut arguments = std::env::args_os().skip(1).map(PathBuf::from);
    let command = arguments.next().ok_or(USAGE)?;
    let source = arguments.next().ok_or(USAGE)?;
    let mut root = None;
    let mut out = None;
    let mut origin = None;
    while let Some(flag) = arguments.next() {
        let value = arguments.next().ok_or(USAGE)?;
        match flag.to_str() {
            Some("--root-key-file") if root.is_none() => root = Some(value),
            Some("--out") if out.is_none() => out = Some(value),
            Some("--public-origin") if origin.is_none() => {
                origin = Some(
                    value
                        .into_os_string()
                        .into_string()
                        .map_err(|_| "public origin must be UTF-8")?,
                );
            }
            _ => return Err(USAGE.into()),
        }
    }
    let root = root.as_deref().ok_or(USAGE)?;
    match (command.to_str(), out) {
        (Some("dry-run"), None) => dry_run(&source, origin.as_deref(), root),
        (Some("run"), Some(out)) => run(&source, &out, origin.as_deref(), root).map(|()| true),
        _ => Err(USAGE.into()),
    }
}

fn main() -> ExitCode {
    match execute() {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}
