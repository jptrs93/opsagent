//! Startup and recovery use the same log and committer as normal writes.
use crate::{LocalHost, Options, genesis, replacement};
use anyhow::{Context, Result, bail, ensure};
use application::local::persist;
use blocklog::Appender;
use datamodel::control::{
    AllSpaces, CustodyEntitlementSelectors as Selector, ExactScope, VerificationLevel,
    VerificationPolicy, WriteTrust,
};
use datamodel::custody::{Holder, Scope};
use datamodel::entities::core::{
    CustodialKey, CustodianPair, CustodySuite, GuardKey, GuardKeyRecovery, LogicalGuardKeyRecovery,
    Node, RootBundle,
};
use datamodel::protocols::{KeyWork, KeyWorkKind, KeyWorkMaterial};
use engine::custody::FIRST_GUARD_VERSION;
use engine::{Committer, Engine};

use runtime::{
    Host, Primary, TenantConfig, pki,
    vault::{MachineKeys, NodeKeys},
};
use std::{fs, os::unix::fs::DirBuilderExt};

pub(super) use runtime::replication::open_log;

/// The leader's TLS identity. A local worker uses the same key.
pub(super) fn local_member(node_keys: &NodeKeys) -> Result<pki::Secondary> {
    pki::Secondary::of(node_keys.machine_keys()).context("member identity")
}

/// The points this machine still holds a share of and may hold, and the
/// pairs it has lost its part of. The custodian of the leader and any other holder join
/// again after the start, from another holder or from the root.
pub(super) fn inventory(
    engine: &Engine,
    node_keys: &NodeKeys,
) -> Result<(std::collections::BTreeSet<[u8; 32]>, Vec<u64>)> {
    let mut live = std::collections::BTreeSet::new();
    let mut lost = vec![];
    let state = &engine.control().expect("a founded cluster").state;
    let leader = control::leader(state).id;
    match node_keys.suite {
        CustodySuite::Standard => {
            for k in engine.records::<CustodialKey>()? {
                if control::may_hold(state, leader, &k.scope.kind) {
                    live.extend(k.public_key().filter(|&p| node_keys.share(p).is_some()));
                }
            }
        }
        CustodySuite::Tdh2a => {
            let local = control::entitlement(state, leader);
            for pair in engine.records::<CustodianPair>()? {
                let mut points = vec![pair.leader_point];
                let own = match pair.holder() {
                    Holder::Entitlement(id) => local.is_some_and(|e| e.value.id == id),
                    Holder::LeaderAndStandbys => true,
                };
                if own {
                    points.push(pair.custodian_point);
                }
                if points.iter().all(|&p| node_keys.share(p).is_some()) {
                    live.extend(points);
                } else {
                    lost.push(pair.id);
                }
            }
        }
    }
    Ok((live, lost))
}

pub(super) fn waiting(engine: &Engine) -> engine::Result<Vec<KeyWork>> {
    let (mut work, _) = engine.key_work()?;
    work.retain(|item| item.kind == KeyWorkKind::NeedsOperator);
    Ok(work)
}

/// Check the log before opening indexes built with another data model.
pub(super) fn check_format(log: &Appender, id: [u8; 32]) -> Result<()> {
    let version = log.reader.get(id, 1)?.version();
    ensure!(
        version == engine::BLOCK_VERSION,
        "block format {version} requires an offline history rewrite before startup"
    );
    Ok(())
}

/// The latest transfer between principals must have been admitted here.
/// Replacing the key of the same leader leaves its admission in force.
pub(super) fn last_promotion(engine: &Engine) -> Result<Option<Vec<u8>>> {
    use datamodel::{Record, control::ControlMutationBody};
    let mut leader = None;
    let mut promotion = None;
    for write in engine.control_sequence(0)? {
        let Some(id) = write.changes.mutations.iter().find_map(|m| match &m.body {
            Some(ControlMutationBody::LeaderAssignment(a)) => Some(a.principal_id),
            _ => None,
        }) else {
            continue;
        };
        if leader.replace(id).is_some_and(|previous| previous != id) {
            promotion = Some(write);
        }
    }
    Ok(promotion.map(|write| write.encoded()))
}

fn check_handover(data: &std::path::Path, engine: &Engine) -> Result<()> {
    if let Some(write) = last_promotion(engine)? {
        let permit =
            fs::read(data.join("member/promoted")).context("missing local handover admission")?;
        ensure!(
            permit == write,
            "another promotion was admitted on this machine"
        );
    }
    Ok(())
}

/// The supervisor needs this identity before starting a host whose
/// history includes a promotion, including after a physical restore.
pub(super) fn save_leader_route(data: &std::path::Path, engine: &Engine) -> Result<()> {
    let node_id = engine.leader_route();
    if !engine::hosting::standalone(node_id) {
        // The agent of this node reads the feed over the cluster listener, as
        // the agent of any other node does.
        let dir = data.join("member");
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&dir)?;
        persist(&dir.join("node.id"), node_id.to_string().as_bytes())?;
    } else {
        persist(
            &data.join("principal.id"),
            control::leader(&engine.control().unwrap().state)
                .id
                .to_string()
                .as_bytes(),
        )?;
    }
    Ok(())
}

pub(super) fn attach(
    options: &Options,
    log: &Appender,
    host: &mut LocalHost,
    found: Option<impl FnOnce() -> Result<RootBundle>>,
) -> Result<TenantConfig> {
    let data = &options.data;
    ensure!(
        !replacement::interrupted(data)?,
        "a leader replacement was interrupted, run opendeploy-node root \
         replace-leader-identity again to finish it"
    );
    let tenants = log.reader.tenants();
    let new = tenants.is_empty();
    let mut created = None;
    let id = match tenants.as_slice() {
        [] => {
            let bundle =
                found.context("primary log is empty, initialize or restore the cluster first")?()?;
            let mut nonce = [0; 32];
            getrandom::fill(&mut nonce)
                .map_err(|_| anyhow::anyhow!("cannot generate tenant identity"))?;
            let machine_keys = MachineKeys::generate().context("generating the machine keys")?;
            let founding = control::Founding {
                bundle,
                leader: datamodel::control::ParticipantKeys::member(
                    machine_keys.principal_key(),
                    pki::Secondary::of(&machine_keys)
                        .context("leader transport identity")?
                        .fingerprint,
                ),
                standbys: vec![],
                leader_entitlement: Some(vec![
                    Selector::AllSpaces(AllSpaces {}),
                    Selector::ExactScope(ExactScope {
                        scope: Scope::Ingress.into(),
                    }),
                ]),
                verification: VerificationPolicy {
                    write_trust: options.write_trust.unwrap_or(WriteTrust::VerifiedWrites),
                    leader_projections: true,
                    worker_minimum: VerificationLevel::Projection,
                },
                nonce,
            };
            let founded = control::genesis(&founding.changes(), &[])
                .context("the root bundle founds no cluster")?;
            let tenant = founded.cluster_id;
            created = Some((machine_keys, founding, founded));
            tenant
        }
        [id] => *id,
        _ => bail!("self-hosted primary requires one tenant, use restore --tenant"),
    };
    if !new {
        check_format(log, id)?;
    }
    let mut engine = runtime::replication::open_engine(data, id)?;
    engine.recover_controlled(&log.reader, id)?;
    let position = engine.control();
    if position.is_some_and(|p| p.state.verification.value.write_trust == WriteTrust::TrustedLeader)
    {
        host.trusted_anchor = engine.block_reference();
    }
    let (node_id, epoch) = match position {
        Some(p) => (
            engine.leader_route(),
            u64::from(control::leadership_epoch(&p.state)),
        ),
        None if !options.local_worker => (
            engine::hosting::principal_route(
                control::leader(&created.as_ref().unwrap().2.state).id,
            ),
            1,
        ),
        None => (1, 1),
    };
    let mut creation = None;
    let key_file = data.join(MachineKeys::FILE);
    // Only an installation that never reached its first block may leave
    // machine keys and a local store behind. The marker holds no key.
    let pending = data.join("founding");
    let custody = data.join("custody");
    let node_keys = if new {
        ensure!(
            !key_file.exists() || pending.try_exists()?,
            "missing log for existing key material"
        );
        let (machine_keys, founding, founded) = created.unwrap();
        creation = Some((founding, founded));
        persist(&pending, b"")?;
        if custody.try_exists()? {
            fs::remove_dir_all(&custody)?;
        }
        persist(&key_file, &machine_keys.file().0)?;
        NodeKeys::new(
            machine_keys,
            options.custody.unwrap_or(CustodySuite::Standard),
        )
    } else {
        NodeKeys::new(
            MachineKeys::read(&key_file).context(
                "missing or invalid node.keys, run opendeploy-node root replace-leader-identity",
            )?,
            engine.custody_suite()?,
        )
    };
    ensure!(
        options.custody.is_none_or(|suite| suite == node_keys.suite),
        "the custody suite is fixed at cluster creation"
    );
    if let Some(p) = position {
        ensure!(
            !log.reader.fenced(&id, epoch)?,
            "local writer retired for this epoch"
        );
        if epoch > 1 {
            check_handover(data, &engine)?;
        }
        ensure!(
            control::leader(&p.state).keys.signing_key == node_keys.machine_keys().principal_key(),
            "local machine is not the authorised leader"
        );
    }
    node_keys.attach_store(&custody)?;
    ensure!(
        new || node_keys.holds_guard(&engine.guard_key()?),
        "node.keys does not open the guard key of this cluster"
    );
    let member = local_member(&node_keys)?;
    host.vault.unlock(node_keys);
    let node_keys = host.vault.current().unwrap();
    let now = host.now();
    let missing = if new {
        vec![]
    } else {
        let (live, missing) = inventory(&engine, &node_keys)?;
        node_keys.sweep(&live)?;
        missing
    };
    // A replacement clears the inventory the previous machine reported.
    let unreported = !new && engine.reported_material(node_id)?.is_none();
    if new || unreported || !missing.is_empty() {
        let mut writer = Committer::new(log.clone());
        writer.attach(id, engine, |id, b| host.verify(id, b))?;
        let root = if new {
            let (founding, founded) = creation.unwrap();
            let recipient = control::guard_recipient(&founded.state);
            let guard = GuardKey {
                id: 1,
                version: FIRST_GUARD_VERSION,
                commitment: Some(node_keys.generate_guard(FIRST_GUARD_VERSION)?),
            };
            let guard_copy = GuardKeyRecovery::from(LogicalGuardKeyRecovery {
                id: 1,
                guard_key_id: guard.id,
                recipient: recipient.into(),
                wrap: node_keys
                    .guard_copy(&id, FIRST_GUARD_VERSION, recipient)
                    .context("sealing the guard key to its recovery recipient")?,
            });
            Some(genesis::Foundation {
                founding,
                guard,
                guard_copy,
            })
        } else {
            None
        };
        writer.run(
            id,
            |engine| {
                engine.start_primary(node_id, epoch, now)?;
                if let Some(foundation) = root {
                    genesis::provision(
                        engine,
                        host,
                        options,
                        foundation,
                        &node_keys,
                        member.fingerprint,
                        now,
                    )?;
                }
                if !missing.is_empty() {
                    engine.retire_pairs(now, &missing)?;
                }
                runtime::report_inventory(engine, id, &node_keys, now)?;
                Ok(())
            },
            |p| host.sign(id, p),
        )?;
        writer.wait()?.context("no startup block")?;
        writer.detach(&id).close()?;
        engine = runtime::replication::open_engine(data, id)?;
        if engine.head().unwrap().seal.signature.is_empty() {
            host.trusted_anchor = engine.block_reference();
        }
    }
    for item in waiting(&engine)? {
        let material = match item.material {
            KeyWorkMaterial::CustodialKeyId(id) => format!("custodial key {id}"),
            KeyWorkMaterial::GuardKeyId(id) => format!("guard key {id}"),
            KeyWorkMaterial::CustodianPairId(id) => format!("custodian pair {id}"),
        };
        log::warn!(target: "opendeploy",
            "No holder can supply {material}. Run opendeploy-node root status for what it takes");
    }
    ensure!(
        engine.leader_transport_key() == Some(member.fingerprint),
        "local transport key does not match the control sequence"
    );
    if !engine::hosting::standalone(node_id) {
        let node = engine
            .latest::<Node>(node_id)?
            .and_then(|row| row.value)
            .context("missing primary")?;
        ensure!(
            node.unredacted.reported.tls_key_fingerprint == member.fingerprint,
            "primary identity mismatch"
        );
    }
    save_leader_route(data, &engine)?;
    if new || pending.try_exists()? {
        println!("Cluster ID: {}", hex::encode(id));
        fs::remove_file(pending)?;
        fs::File::open(data)?.sync_all()?;
    }
    let tenant = TenantConfig {
        id,
        engine,
        primary: Primary {
            node: node_id,
            epoch,
        },
    };
    Ok(tenant)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_start_keeps_only_the_keys_that_the_leader_may_hold() -> Result<()> {
        use datamodel::{
            block::{AuthorKind, EventHeader, WriteEvent},
            entities::core::{CustodialKeyState, Established},
            operation_id::system::{ACQUIRE_CUSTODY, APPLY_CONTROL},
            operations::Mutation,
        };
        use runtime::vault::{Phrase, RootKeys};
        #[derive(clap::Parser)]
        struct Cli {
            #[command(flatten)]
            options: Options,
        }
        let dir = tempfile::tempdir()?;
        let args = ["primary", "--no-local-worker", "--http", "127.0.0.1:8080"];
        let mut options = <Cli as clap::Parser>::parse_from(args).options;
        options.data = dir.path().to_owned();
        // `restate` applies a decision with no authority under this trust alone.
        options.write_trust = Some(WriteTrust::TrustedLeader);
        let (log, writer) = open_log(&options.data)?;
        let mut host = LocalHost::default();
        let root = RootKeys::of(&Phrase::generate().unwrap());
        let found = || Ok(root.bundle());
        let tenant = attach(&options, &log, &mut host, Some(found))?;
        let mut engine = tenant.engine;
        let node_keys = host.vault.current().unwrap();
        let (founded, _) = inventory(&engine, &node_keys)?;
        assert_eq!(founded.len(), 1);

        let time = host.now();
        let restate = |engine: &mut Engine, operation_id, change: Mutation| {
            let event = WriteEvent {
                header: EventHeader {
                    author_kind: AuthorKind::Node,
                    author: 1,
                    session: None,
                    author_time: time,
                    nonce: None,
                    operation_id,
                },
                signature: None,
                mutations: vec![change.into()],
            };
            engine.restate(1, time, &[event]).map(drop)
        };
        let share = custody::Share::restore(CustodySuite::Standard, &[7; 32]).unwrap();
        let point = share.public();
        node_keys.keep(share)?;
        let keys = engine.records::<CustodialKey>()?;
        let mut ingress = keys
            .into_iter()
            .find(|key| key.scope() == Scope::Ingress)
            .unwrap();
        ingress.state = CustodialKeyState::Established(Established { public_key: point });
        let established = Mutation::Update {
            entity: ingress.into(),
            version: 2,
        };
        restate(&mut engine, ACQUIRE_CUSTODY, established)?;
        let (entitled, _) = inventory(&engine, &node_keys)?;
        assert!(entitled.contains(&point));
        assert!(entitled.is_superset(&founded));

        let position = engine.control().unwrap().clone();
        let mut decision = control::Decision::new(&position.state);
        decision.delete_entitlement(control::leader(&position.state).id);
        let ended = runtime::vault::propose(&position, decision.finish())?;
        let ended = Mutation::Update {
            entity: ended.write.into(),
            version: ended.control_seq.0,
        };
        restate(&mut engine, APPLY_CONTROL, ended)?;
        // The leader scope is held by role.
        let (kept, _) = inventory(&engine, &node_keys)?;
        assert_eq!(kept, founded);
        node_keys.sweep(&kept)?;
        let store = options.data.join("custody");
        assert!(!store.join(hex::encode(point)).exists());
        for point in kept {
            assert!(store.join(hex::encode(point)).exists());
        }
        engine.close()?;
        drop(log);
        writer.join().unwrap();
        Ok(())
    }
}
