use super::{Author, Signer, control_line, save, signer_file};
use anyhow::{Result, ensure};
use client::root::{
    Inventory, Operator, SignerFile, Verified, decision_status,
    report::{self, Stated, list, reference, scope},
    writes_status,
};
use datamodel::{
    control::{CustodyScopeIdKind as Scope, SignatureRole},
    entities::core::{CustodialKey, WrappingKeyRef},
    protocols::{ControlSubmission, KeyWork, KeyWorkKind, KeyWorkMaterial, ProposedWrite},
};
use std::{fmt::Write, path::PathBuf};

pub(super) fn position(position: &Verified) -> String {
    let mut out = format!(
        "Cluster ID: {}\nControl sequence: {}\nControl head: {}\n",
        hex::encode(position.cluster_id),
        position.control_seq,
        hex::encode(position.control_head)
    );
    for line in report::facts(&position.state) {
        writeln!(out, "{line}").unwrap();
    }
    out
}

fn material(material: &KeyWorkMaterial) -> String {
    match material {
        KeyWorkMaterial::CustodialKeyId(id) => format!("custodial key {id}"),
        KeyWorkMaterial::GuardKeyId(id) => format!("guard key {id}"),
        KeyWorkMaterial::CustodianPairId(id) => format!("custodian pair {id}"),
    }
}

/// `keys` holds every established custodial key.
pub(super) fn work(item: &KeyWork, keys: &[CustodialKey]) -> String {
    let what = material(&item.material);
    let who = match item.principal_id {
        Some(id) => format!("Principal {id}"),
        None => "A principal".into(),
    };
    match (item.kind, &item.material) {
        (KeyWorkKind::Acquire, _) => {
            format!("{who} is entitled to {what} and does not hold it yet")
        }
        (KeyWorkKind::ProvisionStandby, _) => {
            format!("{who}, a standby, does not hold {what} yet")
        }
        (KeyWorkKind::RewrapCustody, _) => {
            format!("{who} has yet to seal {what} to the current custody recipient")
        }
        (KeyWorkKind::RewrapGuard, _) => {
            format!("{who} has yet to seal {what} to the current guard recipient")
        }
        (KeyWorkKind::NeedsOperator, KeyWorkMaterial::GuardKeyId(_)) => format!(
            "No holder can supply {what}, which has no copy for the current guard recipient. \
             Run opendeploy-node root rewrap-recovery with the key of an earlier copy"
        ),
        (KeyWorkKind::NeedsOperator, KeyWorkMaterial::CustodialKeyId(id)) => {
            match keys.iter().find(|k| k.id == *id).map(|k| &k.scope.kind) {
                None => format!(
                    "No principal with a node is entitled to make {what}, which is pending. Give \
                     one an entitlement that covers it with opendeploy-node root propose \
                     entitlement"
                ),
                Some(of @ Scope::LeaderScope(_)) => format!(
                    "The leader has lost {what} of {}, which no command restores",
                    scope(of)
                ),
                Some(of) => format!(
                    "No holder can supply {what} of {}. Run opendeploy-node root \
                     restore-custody for a principal with an entitlement that covers it",
                    scope(of)
                ),
            }
        }
        (KeyWorkKind::NeedsOperator, KeyWorkMaterial::CustodianPairId(_)) => {
            format!("No holder can supply {what}")
        }
    }
}

pub(super) fn recovery(inventory: &Inventory) -> String {
    let coverage = &inventory.coverage;
    let mut out = String::new();
    let mut copies = |name: &str,
                      id: u64,
                      copies: &[WrappingKeyRef],
                      of: Option<&WrappingKeyRef>| {
        let made = list(copies.iter().map(reference));
        let state = match (copies, of) {
            ([], _) => "no recovery copy".into(),
            (_, None) => format!("copies for {made}"),
            (_, Some(of)) => format!("copies for {made}; none for the current {}", reference(of)),
        };
        writeln!(out, "{name} {id}: {state}").unwrap();
    };
    for key in &coverage.keys {
        let lacks = (!key.current).then_some(&coverage.custody);
        copies("Custodial key", key.key_id, &key.copies, lacks);
    }
    for guard in &coverage.guard_keys {
        let lacks = (!guard.current).then_some(&coverage.guard);
        copies("Guard key", guard.guard_key_id, &guard.copies, lacks);
    }
    match inventory.work.as_slice() {
        [] => out.push_str("Key work: none\n"),
        items => {
            out.push_str("Key work:\n");
            for item in items {
                writeln!(out, "  {}", work(item, &inventory.keys)).unwrap();
            }
        }
    }
    out
}

fn takes(out: &mut String, missing: u64, of: &str, signers: &[u32]) {
    if missing > 0 {
        let plural = if missing == 1 { "" } else { "s" };
        writeln!(
            out,
            "Takes {missing} more signature{plural} of {of}, of signers {}",
            list(signers)
        )
        .unwrap();
    }
}

fn decision(position: &Verified, submission: &ControlSubmission) -> Result<String> {
    let status = decision_status(position, submission)?;
    let mut out = format!(
        "Decision {} of the control sequence\n",
        status.candidate.control_seq
    );
    for line in report::decision_changes(position, submission)? {
        writeln!(out, "{line}").unwrap();
    }
    Ok(out)
}

fn writes(position: &Verified, writes: &[ProposedWrite], stated: &Stated) -> Result<String> {
    let status = writes_status(position, writes)?;
    let mutations: usize = writes.iter().map(|write| write.mutations.len()).sum();
    let mut out = format!(
        "{} of the root on control sequence {}: {}, {mutations} mutations\n",
        match writes.len() {
            1 => "Write".into(),
            count => format!("{count} writes"),
        },
        position.control_seq,
        report::operation(status.operation_id)
    );
    for line in report::write_changes(position, writes, stated) {
        writeln!(out, "{line}").unwrap();
    }
    Ok(out)
}

/// What a file changes, then who has signed it.
pub(super) fn file(position: &Verified, file: &SignerFile, stated: &Stated) -> Result<String> {
    let changes = match file {
        SignerFile::Decision(submission) => decision(position, submission)?,
        SignerFile::Writes(all) => writes(position, all, stated)?,
    };
    Ok(changes + &signatures(position, file)?)
}

pub(super) fn signatures(position: &Verified, file: &SignerFile) -> Result<String> {
    match file {
        SignerFile::Decision(submission) => decision_signatures(position, submission),
        SignerFile::Writes(writes) => write_signatures(position, writes),
    }
}

fn decision_signatures(position: &Verified, submission: &ControlSubmission) -> Result<String> {
    let status = decision_status(position, submission)?;
    let mut out = String::new();
    let signed = submission.write.signatures.iter().map(|signature| {
        let id = signature.principal_id;
        match signature.role {
            SignatureRole::Root => format!("signer {id} of the root"),
            SignatureRole::IncomingRoot => format!("signer {id} of the incoming root"),
            SignatureRole::Grantee => format!("principal {id} under its grant"),
        }
    });
    writeln!(out, "Signed by: {}", list(signed)).unwrap();
    let lacks = &status.outstanding;
    takes(&mut out, lacks.root, "the root", &lacks.root_signers);
    let incoming = &lacks.incoming_signers;
    takes(&mut out, lacks.incoming, "the incoming root", incoming);
    if !lacks.grantees.is_empty() {
        writeln!(
            out,
            "Or the signature of a principal whose grant covers it: {}",
            list(&lacks.grantees)
        )
        .unwrap();
    }
    if status.authorised {
        // A running leader takes a new cluster CA only in the exchange that
        // offers it, and its own replacement not at all.
        let (before, after) = (&position.state, &status.candidate.state);
        let next = if submission.write.changes.effects.is_some() {
            "Finish the replacement with opendeploy-node root replace-leader-identity --submission"
        } else if before.cluster_identity != after.cluster_identity {
            "Send it with opendeploy-node root rotate-cluster-ca --submit"
        } else {
            "Send it with opendeploy-node root submit"
        };
        writeln!(out, "The signatures authorise the decision. {next}").unwrap();
    }
    Ok(out)
}

fn write_signatures(position: &Verified, writes: &[ProposedWrite]) -> Result<String> {
    let status = writes_status(position, writes)?;
    let signed = status.signed.iter();
    let signed = list(signed.map(|id| format!("signer {id} of the root")));
    let mut out = format!("Signed by: {signed}\n");
    takes(&mut out, status.missing, "the root", &status.unsigned);
    if status.missing == 0 {
        out.push_str(match writes.len() {
            1 => "The signatures authorise the write. Send it with opendeploy-node root submit\n",
            _ => {
                "The signatures authorise the writes. Send them with opendeploy-node root submit\n"
            }
        });
    }
    Ok(out)
}

// A checkpoint that the leader stated proves nothing by itself. Verify from
// genesis too and require the same position.
async fn inventory(operator: &mut Operator) -> Result<Inventory> {
    let Some(pin) = operator.checkpoint.take() else {
        return operator.inventory().await;
    };
    let founded = operator.inventory().await?.position;
    let checkpoint = format!("{}:{}", pin.control_seq.0, hex::encode(pin.digest));
    operator.checkpoint = Some(pin);
    let pinned = operator.inventory().await?;
    let at = &pinned.position;
    ensure!(
        (at.control_seq, &at.control_head, &at.state)
            == (founded.control_seq, &founded.control_head, &founded.state),
        "the checkpoint {checkpoint} leads to another control state than genesis, or a decision \
         arrived between the two reads"
    );
    println!("The checkpoint {checkpoint} leads to the control state verified from genesis");
    Ok(pinned)
}

pub(super) async fn run(
    author: Author,
    file: Option<PathBuf>,
    control_out: Option<PathBuf>,
) -> Result<()> {
    let signer = author.connect().await?;
    let proposed = file.as_deref().map(signer_file).transpose()?;
    let mut stated = Stated::default();
    let at = match signer {
        Signer::Root(mut operator) => {
            let inventory = inventory(&mut operator).await?;
            print!("{}", position(&inventory.position));
            print!("{}", recovery(&inventory));
            if let Some(path) = control_out {
                save(&path, control_line(&inventory.control).as_bytes())?;
                println!("Saved the control sequence to {}", path.display());
            }
            if let Some(SignerFile::Writes(writes)) = &proposed {
                stated = operator.stated(&inventory, writes).await?;
            }
            inventory.position
        }
        Signer::Other { position: at, .. } => {
            print!("{}", position(&at));
            *at
        }
    };
    if let Some(proposed) = &proposed {
        print!("{}", super::status::file(&at, proposed, &stated)?);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::root::tests::founded;
    use client::root::{Phrase, RootKeys};
    use datamodel::{
        control::{BlockReference, CustodyScopeId, EntityVersion},
        custody::Scope as Custody,
        entities::core::{CustodialKeyState, CustodySuite, Established, PositiveU64, SpaceNumber},
        protocols::{GuardCoverage, KeyCoverage, RecoveryCoverage},
        wire::ControlSequence,
    };

    fn established(id: u64, scope: impl Into<CustodyScopeId>) -> CustodialKey {
        CustodialKey {
            id,
            scope: scope.into(),
            epoch: PositiveU64(1),
            state: CustodialKeyState::Established(Established {
                public_key: [id as u8; 32],
            }),
        }
    }

    #[test]
    fn work_for_an_operator_names_the_step_that_does_it() {
        let keys = [
            established(1, Custody::Ingress),
            established(2, Custody::Leader),
            established(3, Custody::Space(SpaceNumber(4))),
        ];
        let step = |material| {
            let item = KeyWork {
                kind: KeyWorkKind::NeedsOperator,
                principal_id: None,
                material,
            };
            work(&item, &keys)
        };
        for (key, expected) in [
            (
                1,
                "No holder can supply custodial key 1 of ingress. Run opendeploy-node root \
                 restore-custody for a principal with an entitlement that covers it",
            ),
            (
                2,
                "The leader has lost custodial key 2 of the leader scope, which no command \
                 restores",
            ),
            (
                3,
                "No holder can supply custodial key 3 of space 4. Run opendeploy-node root \
                 restore-custody for a principal with an entitlement that covers it",
            ),
            (
                4,
                "No principal with a node is entitled to make custodial key 4, which is \
                 pending. Give one an entitlement that covers it with opendeploy-node root \
                 propose entitlement",
            ),
        ] {
            assert_eq!(step(KeyWorkMaterial::CustodialKeyId(key)), expected);
        }
        assert_eq!(
            step(KeyWorkMaterial::GuardKeyId(1)),
            "No holder can supply guard key 1, which has no copy for the current guard \
             recipient. Run opendeploy-node root rewrap-recovery with the key of an earlier copy"
        );
    }

    #[test]
    fn the_status_of_a_cluster_with_a_pending_rewrap_names_the_keys_that_wait() {
        let keys = RootKeys::of(&Phrase::generate().unwrap());
        let (position, founding) = founded(&keys, 1, &[]);
        let version = |version| WrappingKeyRef {
            recipient_id: 1,
            version: EntityVersion(version),
        };
        let guard = WrappingKeyRef {
            recipient_id: 2,
            version: EntityVersion(1),
        };
        let inventory = Inventory {
            control: ControlSequence {
                checkpoint: None,
                first: EntityVersion(1),
                writes: vec![founding],
            },
            head: BlockReference {
                block_seq: 4,
                write_seq: 9,
                core_head_hash: [1; 32],
                reported_head_hash: [2; 32],
            },
            leader_time: 0,
            suite: CustodySuite::Standard,
            keys: vec![
                established(1, Custody::Leader),
                established(2, Custody::Ingress),
                established(3, Custody::Space(SpaceNumber(1))),
            ],
            guard_keys: vec![],
            coverage: RecoveryCoverage {
                custody: version(2),
                guard: guard.clone(),
                keys: vec![
                    KeyCoverage {
                        key_id: 1,
                        copies: vec![version(1), version(2)],
                        current: true,
                    },
                    KeyCoverage {
                        key_id: 2,
                        copies: vec![version(1)],
                        current: false,
                    },
                    KeyCoverage {
                        key_id: 3,
                        copies: vec![],
                        current: false,
                    },
                ],
                guard_keys: vec![GuardCoverage {
                    guard_key_id: 1,
                    copies: vec![guard],
                    current: true,
                }],
            },
            work: vec![
                KeyWork {
                    kind: KeyWorkKind::RewrapCustody,
                    principal_id: Some(2),
                    material: KeyWorkMaterial::CustodialKeyId(2),
                },
                KeyWork {
                    kind: KeyWorkKind::NeedsOperator,
                    principal_id: None,
                    material: KeyWorkMaterial::CustodialKeyId(3),
                },
            ],
            position,
        };
        let state = super::position(&inventory.position);
        for line in [
            format!(
                "Cluster ID: {}\n",
                hex::encode(inventory.position.cluster_id)
            ),
            "Control sequence: 1\n".into(),
            "Root: 1 of 1 signers, principals 1\n".into(),
            "Leader: principal 2, leadership epoch 1\n".into(),
            "Standbys: none\n".into(),
            "Write trust: verified-writes\n".into(),
            "Worker minimum: projection\n".into(),
            "Custodian minimum: redacted\n".into(),
            format!("Cluster CA fingerprint: {}\n", "07".repeat(32)),
            "Custody recipient: 1\n".into(),
            format!(
                "Recipient 2: version 1, ml-kem-768-x25519 {}\n",
                hex::encode(keys.guard.wrapping_key().public_key)
            ),
            format!("Principal 2: ed25519 {}\n", "11".repeat(32)),
            "Entitlement 1: principal 2 for all spaces\n".into(),
        ] {
            assert!(state.contains(&line), "{line:?} is not in\n{state}");
        }
        assert_eq!(
            recovery(&inventory),
            "Custodial key 1: copies for recipient 1 version 1, recipient 1 version 2\n\
             Custodial key 2: copies for recipient 1 version 1; none for the current recipient \
             1 version 2\n\
             Custodial key 3: no recovery copy\n\
             Guard key 1: copies for recipient 2 version 1\n\
             Key work:\n  \
             Principal 2 has yet to seal custodial key 2 to the current custody recipient\n  \
             No holder can supply custodial key 3 of space 1. Run opendeploy-node root \
             restore-custody for a principal with an entitlement that covers it\n"
        );
    }
}
