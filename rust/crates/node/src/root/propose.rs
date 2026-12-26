use super::{Author, NewFile, Signer, public_key, recovery, status};
use anyhow::{Context, Result};
use clap::{Args, Subcommand};
use client::root::{
    Proposal, Purpose, SignerFile, Stranded, Verified, authorised, decision_file,
    report::{self, Stated},
    sign_decision, stranded, submit_decision,
};
use datamodel::control::{
    AllSpaces, ControlPermission, CustodyEntitlementSelectors as Selector, CustodyScopeId,
    CustodyScopeIdKind, ExactScope, IngressScope, SigningKey, SpaceScope, VerificationLevel,
    WriteTrust,
};
use datamodel::protocols::ControlSubmission;
use std::path::{Path, PathBuf};

#[derive(Args)]
pub(crate) struct Proposer {
    #[command(flatten)]
    author: Author,
    /// New file for the decision, with the signature of this device, for
    /// the other signers. Never overwritten. Without it the decision goes
    /// to the leader at once, which takes a root of one signer or a grant.
    #[arg(long)]
    out: Option<PathBuf>,
}

#[derive(Args)]
#[group(required = true, multiple = false)]
pub(crate) struct Subject {
    /// The ID of a principal, as root status lists it.
    #[arg(long)]
    principal: Option<u32>,
    /// The signing key of a node or of a key file (64 hex digits). The
    /// decision creates its principal.
    #[arg(long, value_parser = public_key)]
    key: Option<SigningKey>,
}

#[derive(Args)]
#[group(required = true, multiple = false)]
pub(crate) struct Appointment {
    /// The ID of the principal to appoint.
    #[arg(long)]
    add: Option<u32>,
    /// The signing key of an enrolled node to appoint (64 hex digits). The
    /// decision creates its principal. The leader refuses the key of a
    /// machine that is no node of the cluster.
    #[arg(long, value_parser = public_key)]
    add_key: Option<SigningKey>,
    /// The ID of the principal that stops being a standby.
    #[arg(long)]
    remove: Option<u32>,
}

impl Subject {
    fn of(self, proposal: &mut Proposal<'_>) -> u32 {
        match (self.principal, self.key) {
            (Some(id), _) => id,
            (None, Some(key)) => proposal.create_principal(key),
            (None, None) => unreachable!("clap requires a principal or a key"),
        }
    }
}

fn level(name: &str) -> Result<VerificationLevel, String> {
    use VerificationLevel::*;
    [Projection, Redacted, Entities, AuthenticatedReplay]
        .into_iter()
        .find(|level| report::level(*level) == name)
        .ok_or_else(|| "expected projection, redacted, entities or authenticated-replay".into())
}

fn permission(name: &str) -> Result<ControlPermission, String> {
    use ControlPermission::*;
    [
        Promote,
        ManageStandbys,
        ManageCustodyEntitlements,
        ManageDistributors,
    ]
    .into_iter()
    .find(|permission| report::permission(*permission) == name)
    .ok_or_else(|| {
        "expected promote, manage-standbys, manage-custody-entitlements or manage-distributors"
            .into()
    })
}

#[derive(Subcommand)]
pub(crate) enum Propose {
    /// Change the signers of the root or its threshold. A signer that the
    /// decision adds signs it too, with root sign --control.
    Signers {
        #[command(flatten)]
        proposer: Proposer,
        /// The signing key of a new signer, as its root key prints it.
        #[arg(long, value_parser = public_key)]
        add: Vec<SigningKey>,
        /// The principal ID of a signer to remove. Its principal is deleted.
        #[arg(long)]
        remove: Vec<u32>,
        /// How many signers a decision of the root takes afterwards.
        #[arg(long)]
        threshold: Option<u64>,
    },
    /// Appoint a standby of the leader, or remove one.
    Standby {
        #[command(flatten)]
        proposer: Proposer,
        #[command(flatten)]
        change: Appointment,
    },
    /// Say which custodial keys a principal may hold: the keys of every
    /// space, of single spaces, of ingress. With no scope the principal
    /// loses its entitlement.
    Entitlement {
        #[command(flatten)]
        proposer: Proposer,
        #[command(flatten)]
        subject: Subject,
        /// The keys of every space, also of spaces made later.
        #[arg(long)]
        all_spaces: bool,
        /// The key of ingress, which opens TLS private keys.
        #[arg(long)]
        ingress: bool,
        /// The keys of one space, by its number.
        #[arg(long = "space")]
        spaces: Vec<u32>,
    },
    /// Let a principal sign some decisions alone, in place of the root.
    /// With no permission the principal loses its grant.
    Grant {
        #[command(flatten)]
        proposer: Proposer,
        #[command(flatten)]
        subject: Subject,
        /// promote, manage-standbys, manage-custody-entitlements or
        /// manage-distributors.
        #[arg(long = "permission", value_parser = permission)]
        permissions: Vec<ControlPermission>,
    },
    /// Give a recovery recipient a new key, which this command generates.
    /// Recovery copies made afterwards open only with the private key that
    /// it saves.
    Recipient {
        #[command(flatten)]
        proposer: Proposer,
        #[command(flatten)]
        purpose: recovery::Kind,
        /// New file for the 32 bytes of the private key. Never overwritten.
        /// Keep it as you keep a phrase.
        #[arg(long)]
        key_out: PathBuf,
        /// Make a recipient of its own for the key and select it, in place
        /// of a new version of the current recipient.
        #[arg(long)]
        new: bool,
    },
    /// Change the write trust of the cluster, or the least verification
    /// that a worker or a custodian runs with.
    Trust {
        #[command(flatten)]
        proposer: Proposer,
        /// trusted-leader or verified-writes.
        #[arg(long, value_parser = primary::parse_trust)]
        write_trust: Option<WriteTrust>,
        /// projection, redacted, entities or authenticated-replay.
        #[arg(long, value_parser = level)]
        worker_minimum: Option<VerificationLevel>,
        /// projection, redacted, entities or authenticated-replay.
        #[arg(long, value_parser = level)]
        custodian_minimum: Option<VerificationLevel>,
    },
}

/// A signed decision that either goes to a file or has every signature.
struct Prepared {
    signer: Signer,
    position: Verified,
    submission: ControlSubmission,
}

async fn prepare(
    author: Author,
    out: Option<&Path>,
    build: impl FnOnce(&mut Proposal<'_>) -> Result<()>,
) -> Result<Prepared> {
    let signer = author.connect().await?;
    let position = signer.position().await?;
    let mut proposal = Proposal::new(&position);
    build(&mut proposal)?;
    let mut submission = proposal.finish()?;
    sign_decision(&position, &mut submission, signer.key())?;
    if out.is_none() {
        authorised(&position, &submission)?;
    }
    Ok(Prepared {
        signer,
        position,
        submission,
    })
}

impl Prepared {
    async fn send(self, out: Option<NewFile<'_>>) -> Result<()> {
        let Some(out) = out else {
            submit_decision(&self.signer.client().await?, self.submission).await?;
            println!("The leader accepted the decision");
            return Ok(());
        };
        let path = out.path;
        out.write(decision_file(&self.submission).as_bytes())?;
        println!("Saved the decision to {}", path.display());
        let file = SignerFile::Decision(self.submission);
        print!(
            "{}",
            status::file(&self.position, &file, &Stated::default())?
        );
        Ok(())
    }
}

async fn decide(
    proposer: Proposer,
    build: impl FnOnce(&mut Proposal<'_>) -> Result<()>,
) -> Result<()> {
    let out = proposer.out.as_deref();
    let prepared = prepare(proposer.author, out, build).await?;
    prepared.send(out.map(NewFile::create).transpose()?).await
}

/// Which key of a current recipient may leave with a phrase, and the steps
/// that move the recipient to a key of its own first.
fn warning(found: Stranded) -> String {
    let name = match found.purpose {
        Purpose::Custody => "custody",
        Purpose::Guard => "guard",
    };
    let source = match found.signer {
        Some(id) => format!(
            "the phrase of signer {id}, which leaves the root, derives the private key of the \
             current {name} recipient."
        ),
        None => format!(
            "the phrase of a signer that leaves the root may derive the private key of the \
             current {name} recipient. This device cannot tell, since its own phrase does not. \
             If it does,"
        ),
    };
    let rotate = match found.signer {
        Some(_) => "Rotate",
        None => "rotate",
    };
    format!(
        "Warning: {source} {rotate} the recipient before this decision: opendeploy-node root \
         propose recipient --{name} --key-out KEY, then root rewrap-recovery and root \
         check-recovery --{name}-recipient-key KEY. Until then keep that phrase. It still opens \
         the recovery copies as the file of --{name}-recipient-key"
    )
}

fn scope(kind: CustodyScopeIdKind) -> Selector {
    Selector::ExactScope(ExactScope {
        scope: CustodyScopeId { kind },
    })
}

async fn recipient(proposer: Proposer, purpose: Purpose, new: bool, key_out: &Path) -> Result<()> {
    let out = proposer.out.as_deref();
    let mut secret = None;
    let prepared = prepare(proposer.author, out, |proposal| {
        secret = Some(if new {
            proposal.select_new_recipient(purpose)?
        } else {
            proposal.rotate_recipient(purpose)?
        });
        Ok(())
    })
    .await?;
    let secret = secret.expect("the proposal made a key");
    let key = NewFile::create(key_out)?;
    let out = out.map(NewFile::create).transpose()?;
    key.write(&*secret)?;
    println!(
        "Saved the private key of the recipient to {}",
        key_out.display()
    );
    prepared.send(out).await.with_context(|| {
        format!(
            "{} holds the key of a recipient only if the leader took the decision, which \
             opendeploy-node root status shows",
            key_out.display()
        )
    })
}

pub(super) async fn run(action: Propose) -> Result<()> {
    match action {
        Propose::Signers {
            proposer,
            add,
            remove,
            threshold,
        } => {
            let out = proposer.out.as_deref();
            let prepared = prepare(proposer.author, out, |proposal| {
                for key in add {
                    let id = proposal.create_principal(key);
                    proposal.root.signers.push(id);
                }
                for &id in &remove {
                    proposal.root.signers.retain(|signer| *signer != id);
                    proposal.delete_principal(id)?;
                }
                if let Some(threshold) = threshold {
                    proposal.root.threshold = threshold;
                }
                Ok(())
            })
            .await?;
            let keys = match &prepared.signer {
                Signer::Root(operator) => Some(&operator.keys),
                Signer::Other { .. } => None,
            };
            for found in stranded(&prepared.position, keys, &remove) {
                println!("{}", warning(found));
            }
            prepared.send(out.map(NewFile::create).transpose()?).await
        }
        Propose::Standby { proposer, change } => {
            decide(proposer, |proposal| {
                if let Some(id) = change.remove {
                    return proposal.remove_standby(id);
                }
                let id = match (change.add, change.add_key) {
                    (Some(id), _) => id,
                    (None, Some(key)) => proposal.create_principal(key),
                    (None, None) => unreachable!("clap requires one of the three"),
                };
                proposal.appoint_standby(id);
                Ok(())
            })
            .await
        }
        Propose::Entitlement {
            proposer,
            subject,
            all_spaces,
            ingress,
            spaces,
        } => {
            let mut selectors = vec![];
            if all_spaces {
                selectors.push(Selector::AllSpaces(AllSpaces {}));
            }
            if ingress {
                selectors.push(scope(CustodyScopeIdKind::IngressScope(IngressScope {})));
            }
            let space = |id| scope(CustodyScopeIdKind::SpaceScope(SpaceScope { id }));
            selectors.extend(spaces.into_iter().map(space));
            decide(proposer, |proposal| {
                let principal = subject.of(proposal);
                proposal.set_entitlement(principal, selectors);
                Ok(())
            })
            .await
        }
        Propose::Grant {
            proposer,
            subject,
            permissions,
        } => {
            decide(proposer, |proposal| {
                let principal = subject.of(proposal);
                proposal.set_grant(principal, permissions);
                Ok(())
            })
            .await
        }
        Propose::Recipient {
            proposer,
            purpose,
            key_out,
            new,
        } => recipient(proposer, purpose.purpose(), new, &key_out).await,
        Propose::Trust {
            proposer,
            write_trust,
            worker_minimum,
            custodian_minimum,
        } => {
            decide(proposer, |proposal| {
                let policy = &mut proposal.verification;
                policy.write_trust = write_trust.unwrap_or(policy.write_trust);
                policy.worker_minimum = worker_minimum.unwrap_or(policy.worker_minimum);
                policy.custodian_minimum = custodian_minimum.unwrap_or(policy.custodian_minimum);
                Ok(())
            })
            .await
        }
    }
}
