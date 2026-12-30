//! Converts the store of a Go primary into the data directory of a Rust
//! primary and checks the result. The store and the data directory of the
//! Go primary are read alone, and every file is written under the new
//! directory.
use std::{
    path::{Path, PathBuf},
    process::ExitCode,
};

const USAGE: &str = "usage: primary-migration --out <new directory> \
    [--data <data directory of the Go primary>] [--db <copy of its primary.db>]

  --data  The data directory of the stopped Go primary. Its machine key opens
          the secrets. Without it the history is converted alone, with the
          secrets under the seal of the Go primary, which no Rust primary opens.
  --db    The store to convert. Defaults to primary.db of the data directory.
  --out   The directory to make. It holds everything the conversion writes.";

struct Arguments {
    data: Option<PathBuf>,
    db: PathBuf,
    out: PathBuf,
}

fn arguments() -> Option<Arguments> {
    let (mut data, mut db, mut out) = (None, None, None);
    let mut args = std::env::args_os().skip(1);
    while let Some(name) = args.next() {
        let slot = match name.to_str()? {
            "--data" => &mut data,
            "--db" => &mut db,
            "--out" => &mut out,
            _ => return None,
        };
        if slot.replace(PathBuf::from(args.next()?)).is_some() {
            return None;
        }
    }
    Some(Arguments {
        db: db.or_else(|| Some(data.as_ref()?.join("primary.db")))?,
        data,
        out: out?,
    })
}

/// The new directory is made beside nothing of the Go primary.
fn outside(out: &Path, data: &Path) -> primary_migration::Result<()> {
    let parent = match out.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.canonicalize()?,
        _ => std::env::current_dir()?,
    };
    if parent.starts_with(data.canonicalize()?) {
        return Err("the new directory is inside the data directory of the Go primary".into());
    }
    Ok(())
}

fn run(arguments: Arguments) -> primary_migration::Result<()> {
    let Arguments { data, db, out } = arguments;
    if out.try_exists()? {
        return Err(format!("{} exists already", out.display()).into());
    }
    if let Some(data) = &data {
        outside(&out, data)?;
    }
    let founding = primary_migration::prepared(&db)?;
    let keys = match &data {
        Some(data) => Some(primary_migration::Keys::open(&db, data)?),
        None => None,
    };
    let report = primary_migration::convert(&db, &out, &founding, keys.as_ref())?;
    let scratch = out.join("check");
    std::fs::create_dir(&scratch)?;
    let checked = primary_migration::check(&out, &report, &scratch);
    std::fs::remove_dir_all(&scratch)?;
    checked?;
    let opened = match &keys {
        Some(keys) => Some(primary_migration::check_secrets(&db, &out, &report, keys)?),
        None => None,
    };
    let tenant: String = report.tenant.iter().map(|b| format!("{b:02x}")).collect();
    println!("tenant {tenant}");
    println!("primary node {}", report.primary_node);
    println!(
        "{} source blocks became {} blocks of {} writes and {} mutations",
        report.source_blocks, report.blocks, report.writes, report.mutations
    );
    println!(
        "left out: {} mutations of deleted entities, {} key records of the Go primary, {} deletes of assets that were never created",
        report.dropped, report.legacy_keys, report.skipped_deletes
    );
    println!(
        "{} references of old deployment versions to deleted entities stripped",
        report.stripped_references
    );
    println!(
        "{} asset contents ({} archived), {} ingresses, {} user keys ({} revoked), {} password hashes discarded, {} sessions",
        report.contents,
        report.archived,
        report.ingresses,
        report.user_keys,
        report.revoked_keys,
        report.password_hashes,
        report.read_sessions
    );
    println!(
        "{} versions that change nothing left out, {} policies now name their spaces, {} repeated asset pins mapped to surviving content",
        report.unchanged, report.expanded_policies, report.repeated_asset_pins
    );
    println!(
        "{} nodes moved to the version of their profile at the cut",
        report.repinned_nodes
    );
    if !report.users_without_login_key.is_empty() {
        println!(
            "WARNING: users with no usable sign-in key: {:?}",
            report.users_without_login_key
        );
    }
    for shared in &report.shared {
        println!(
            "hostname {} is held by deployment {} and withheld from {:?}",
            shared.hostname, shared.holder, shared.withheld
        );
    }
    if report.system_secrets != 0 || !report.copied_secrets.is_empty() {
        println!(
            "{} secrets of a space the settings alone name are system secrets",
            report.system_secrets
        );
        for c in &report.copied_secrets {
            println!(
                "secret {} version {}, which the settings and a deployment name, is copied to system secret {} version {}",
                c.source, c.source_version, c.copy, c.version
            );
        }
    }
    for (entity_type, here, there) in &report.reused_ids {
        println!(
            "entity type {entity_type}: the next id is {here}, the Go primary was at {there}, so ids of deleted entities are given out again"
        );
    }
    println!(
        "the log replays to the converted state, and every event holds the mutations of its operation"
    );
    match opened {
        Some(opened) => println!(
            "{} secret versions sealed to the key of their space and {} under the master open to the values of the source",
            opened.custodial, opened.system
        ),
        None => println!(
            "no keys: the secrets keep the seal of the Go primary, and no Rust primary starts on this directory"
        ),
    }
    Ok(())
}

fn main() -> ExitCode {
    let Some(arguments) = arguments() else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    match run(arguments) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("Error: {error}");
            ExitCode::FAILURE
        }
    }
}
