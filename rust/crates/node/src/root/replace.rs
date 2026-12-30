use super::{Digest, digest, status};
use anyhow::{Context, Result};
use clap::Args;
use primary::{Outcome, Replacement};
use std::path::PathBuf;

/// Replace the leader identity on this host while the service is stopped.
#[derive(Args)]
pub(crate) struct Replace {
    #[arg(long, default_value = crate::DATA)]
    data: PathBuf,
    /// Restore this physical backup into a new data directory first.
    #[arg(long)]
    backup: Option<PathBuf>,
    /// Independently verified 64-digit hex cluster ID.
    #[arg(long, value_parser = digest)]
    trusted_genesis: Digest,
    /// The 24 words of a signer of the root. Each run adds the signature
    /// of its phrase. Keep the file off this host afterwards.
    #[arg(long, required_unless_present = "submission")]
    phrase_file: Option<PathBuf>,
    /// The decision file of a root of several signers. The first run
    /// stages the new keys and writes the file. A signer adds its signature
    /// by a run with its phrase, or on its own device with root sign
    /// --control. The run that has the last signature replaces the identity.
    #[arg(long)]
    submission: Option<PathBuf>,
    /// The core head hash that the replacement has to extend, as a trusted
    /// source gave it. Required after losing a leader. Isolate the old
    /// writer and check for newer or conflicting histories first.
    #[arg(long, value_parser = digest)]
    accept_head: Option<Digest>,
    /// A head seen elsewhere, as BLOCK:HASH. Refuse a history without it.
    #[arg(long, value_parser = known_head)]
    known_head: Vec<(u64, Digest)>,
}

fn known_head(text: &str) -> Result<(u64, Digest)> {
    let (block, hash) = text.split_once(':').context("expected BLOCK:HASH")?;
    Ok((block.parse()?, digest(hash)?))
}

pub(super) fn run(args: Replace) -> Result<()> {
    if let Some(source) = &args.backup {
        runtime::restore(
            source,
            &args.data,
            runtime::backup::Selection::Tenant(args.trusted_genesis),
        )?;
        println!("Restored {} to {}", source.display(), args.data.display());
    }
    let staging = args.data.join("replacement");
    let submission = args.submission.map(std::path::absolute).transpose()?;
    let outcome = primary::replace_leader_identity(&Replacement {
        data: args.data,
        trusted_genesis: args.trusted_genesis,
        phrase_file: args.phrase_file,
        submission: submission.clone(),
        accept_head: args.accept_head,
        known_heads: args.known_head,
    })?;
    let done = match outcome {
        Outcome::Replaced(done) => done,
        Outcome::Staged { missing } => {
            let file = submission.expect("a staged replacement has a decision file");
            println!(
                "Staged the new identity. The decision in {} takes {missing} more of the \
                 signatures of the root. A signer adds its signature by a run of this command \
                 with the same --submission and its phrase, or on its own device with \
                 opendeploy-node root sign --control. A run with the last signature finishes \
                 the replacement, and the node does not start before that. To give it up, \
                 remove {} and the decision file",
                file.display(),
                staging.display()
            );
            return Ok(());
        }
    };
    println!(
        "Leader principal {} has a new identity since epoch {}, block {}",
        done.principal_id, done.epoch, done.block
    );
    for item in &done.work {
        println!("{}", status::work(item, &done.keys));
    }
    Ok(())
}

#[derive(Args)]
pub(crate) struct Unlock {
    #[arg(long, default_value = crate::DATA)]
    data: PathBuf,
    /// Independently verified 64-digit hex cluster ID.
    #[arg(long, value_parser = digest)]
    trusted_genesis: Digest,
    /// A phrase that derives historical recovery keys.
    #[arg(long)]
    phrase_file: Option<PathBuf>,
    /// The private key or phrase of a custody recipient.
    #[arg(long)]
    custody_recipient_key: Option<PathBuf>,
    /// The private key or phrase of a guard recipient.
    #[arg(long)]
    guard_recipient_key: Option<PathBuf>,
}

pub(super) fn unlock(args: Unlock) -> Result<()> {
    primary::unlock_leader(
        &args.data,
        args.trusted_genesis,
        args.phrase_file.as_deref(),
        args.custody_recipient_key.as_deref(),
        args.guard_recipient_key.as_deref(),
    )
}
