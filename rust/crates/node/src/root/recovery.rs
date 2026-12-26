use super::{Root, save, status};
use anyhow::{Context, Result, ensure};
use clap::Args;
use client::root::{
    Inventory, Operator, Purpose, SignerFile, recovery_key,
    report::{list, reference},
    sign_writes, unrecovered, write_file,
};
use datamodel::{control::EntityVersion, entities::core::WrappingKeyRef, protocols::ProposedWrite};
use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
};
use zeroize::Zeroizing;

#[derive(Args)]
#[group(required = true, multiple = false)]
pub(crate) struct Kind {
    /// The recipient of the copies of custodial keys.
    #[arg(long)]
    custody: bool,
    /// The recipient of the copies of guard keys.
    #[arg(long)]
    guard: bool,
}

impl Kind {
    pub(super) fn purpose(&self) -> Purpose {
        if self.custody {
            Purpose::Custody
        } else {
            Purpose::Guard
        }
    }
}

#[derive(Args)]
pub(crate) struct HeldCustody {
    /// The private key of a custody recipient that the phrase of
    /// --phrase-file does not derive: a file of 32 bytes, as root propose
    /// recipient --key-out or the browser saved it, or the phrase file of a
    /// signer that has left the root.
    #[arg(long)]
    custody_recipient_key: Option<PathBuf>,
}

#[derive(Args)]
pub(crate) struct Held {
    #[command(flatten)]
    custody: HeldCustody,
    /// The private key of a guard recipient that the phrase of
    /// --phrase-file does not derive: a file of 32 bytes, as root propose
    /// recipient --key-out or the browser saved it, or the phrase file of a
    /// signer that has left the root.
    #[arg(long)]
    guard_recipient_key: Option<PathBuf>,
}

fn key(purpose: Purpose, path: &Path) -> Result<Zeroizing<[u8; 32]>> {
    let kept = fs::read(path).with_context(|| format!("reading {}", path.display()))?;
    recovery_key(purpose, &Zeroizing::new(kept)).with_context(|| {
        format!(
            "{} holds neither a 32-byte key nor a phrase of 24 words",
            path.display()
        )
    })
}

impl HeldCustody {
    fn hold(&self, operator: &mut Operator) -> Result<()> {
        if let Some(path) = &self.custody_recipient_key {
            operator.hold(Purpose::Custody, key(Purpose::Custody, path)?);
        }
        Ok(())
    }
}

impl Held {
    fn hold(&self, operator: &mut Operator) -> Result<()> {
        self.custody.hold(operator)?;
        if let Some(path) = &self.guard_recipient_key {
            operator.hold(Purpose::Guard, key(Purpose::Guard, path)?);
        }
        Ok(())
    }
}

pub(super) async fn check(root: Root, held: &Held) -> Result<()> {
    let mut operator = root.connect().await?;
    held.hold(&mut operator)?;
    let inventory = operator.inventory().await?;
    let checks = operator.check_recovery(&inventory).await?;
    for check in &checks {
        let lists = [
            ("opened custodial keys", &check.keys),
            ("opened guard keys", &check.guard_keys),
            ("did not open custodial keys", &check.keys_unopened),
            ("did not open guard keys", &check.guard_keys_unopened),
        ];
        let sorted = |ids: &Vec<u64>| list(ids.iter().collect::<BTreeSet<_>>());
        let found: Vec<_> = lists
            .into_iter()
            .filter(|(_, ids)| !ids.is_empty())
            .map(|(what, ids)| format!("{what} {}", sorted(ids)))
            .collect();
        println!(
            "Copies for {}{}: {}",
            reference(&check.recipient),
            if check.current {
                ", the current one"
            } else {
                ", an earlier one"
            },
            found.join("; ")
        );
    }
    let lost = unrecovered(&inventory, &checks);
    ensure!(
        lost.is_empty(),
        "the keys of this device open no copy for the current recipients of {lost}"
    );
    println!("The keys of this device recover every custodial key and every guard key");
    Ok(())
}

async fn save_writes(
    operator: &Operator,
    inventory: &Inventory,
    mut writes: Vec<ProposedWrite>,
    path: &Path,
) -> Result<()> {
    let position = &inventory.position;
    sign_writes(position, &mut writes, &operator.keys.signing)?;
    let stated = operator.stated(inventory, &writes).await?;
    save(path, write_file(&writes).as_bytes())?;
    println!("Saved {} writes to {}", writes.len(), path.display());
    let file = SignerFile::Writes(writes);
    print!("{}", status::file(position, &file, &stated)?);
    Ok(())
}

#[derive(Args)]
pub(crate) struct Rewrap {
    #[command(flatten)]
    root: Root,
    #[command(flatten)]
    held: Held,
    /// New file for the writes, with the signature of this device, for the
    /// other signers. Never overwritten. Without it the writes go to the
    /// leader at once, which takes a root of one signer.
    #[arg(long)]
    out: Option<PathBuf>,
}

pub(super) async fn rewrap(cmd: Rewrap) -> Result<()> {
    let mut operator = cmd.root.connect().await?;
    cmd.held.hold(&mut operator)?;
    let made = match &cmd.out {
        None => operator.rewrap_recovery().await?,
        Some(path) => {
            let inventory = operator.inventory().await?;
            let made = operator.rewrap(&inventory).await?;
            if !made.writes.is_empty() {
                save_writes(&operator, &inventory, made.writes.clone(), path).await?;
            }
            made
        }
    };
    if made.keys.is_empty() && made.guard_keys.is_empty() {
        println!("The keys of this device have no copy to make");
    } else {
        println!(
            "New copies for the current recipients: custodial keys {}, guard keys {}",
            list(&made.keys),
            list(&made.guard_keys)
        );
    }
    if !made.keys_left.is_empty() || !made.guard_keys_left.is_empty() {
        println!(
            "No copy for the current recipients and no earlier copy that the keys of this \
             device open: custodial keys {}, guard keys {}",
            list(&made.keys_left),
            list(&made.guard_keys_left)
        );
    }
    Ok(())
}

#[derive(Args)]
pub(crate) struct Retire {
    #[command(flatten)]
    root: Root,
    #[command(flatten)]
    held: Held,
    #[command(flatten)]
    kind: Kind,
    /// The ID of an earlier recipient, where root propose recipient --new
    /// selected another one since. Without it, the current recipient of
    /// the purpose.
    #[arg(long)]
    recipient: Option<u32>,
    /// The earlier version of the recipient whose copies are deleted.
    #[arg(long)]
    version: u32,
    /// New file for the writes, with the signature of this device, for the
    /// other signers. Never overwritten. Without it the writes go to the
    /// leader at once, which takes a root of one signer.
    #[arg(long)]
    out: Option<PathBuf>,
}

pub(super) async fn retire(cmd: Retire) -> Result<()> {
    let mut operator = cmd.root.connect().await?;
    cmd.held.hold(&mut operator)?;
    let inventory = operator.inventory().await?;
    let current = match cmd.kind.purpose() {
        Purpose::Custody => &inventory.coverage.custody,
        Purpose::Guard => &inventory.coverage.guard,
    };
    let recipient = WrappingKeyRef {
        recipient_id: cmd.recipient.unwrap_or(current.recipient_id),
        version: EntityVersion(cmd.version),
    };
    let Some(path) = &cmd.out else {
        let copies = operator.retire_recovery_copies(recipient).await?;
        println!("Deleted {copies} recovery copies");
        return Ok(());
    };
    let writes = operator.retire(&inventory, recipient).await?;
    save_writes(&operator, &inventory, writes, path).await
}

#[derive(Args)]
pub(crate) struct Restore {
    #[command(flatten)]
    root: Root,
    #[command(flatten)]
    held: HeldCustody,
    #[arg(long, value_parser = clap::value_parser!(u32).range(1..))]
    principal: u32,
}

pub(super) async fn restore(cmd: Restore) -> Result<()> {
    let mut operator = cmd.root.connect().await?;
    cmd.held.hold(&mut operator)?;
    let principal = cmd.principal;
    match operator.restore_custody(principal).await? {
        0 => println!("Principal {principal} already holds every custodial key"),
        count => println!("Principal {principal} took {count} custodial keys"),
    }
    Ok(())
}
