//! Startup and recovery use the same log and committer as normal writes.
use crate::{LocalHost, Options, genesis, replacement};
use anyhow::{Context, Result, bail, ensure};
use application::local::persist;
use blocklog::{Appender, Log};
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
use matstate::PageSize;
use runtime::{
    Host, Primary, TenantConfig, enrollment, pki,
    vault::{NodeKeys, Seed},
};
use std::{
    fs,
    os::unix::fs::DirBuilderExt,
    path::{Path, PathBuf},
    thread::JoinHandle,
    time::Duration,
};
use tokio::{sync::watch, time::Instant};

pub(super) fn open_log(data: &Path) -> Result<(Appender, JoinHandle<()>)> {
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(data)?;
    Ok(Log::open(data, 128 << 20)?.start(4 << 20)?)
}

/// The TLS identity of the leader's node, which its worker also derives
/// from the seed. The worker receives no CA or server private key.
pub(super) fn local_member(node_keys: &NodeKeys) -> Result<pki::Secondary> {
    pki::Secondary::of(node_keys.seed()).context("member identity")
}

/// The local worker also reconnects using mutual TLS. Keep its node identity
/// and replace its certificate when a control decision replaces the issuer.
pub(super) struct LocalMember {
    dir: PathBuf,
    key: pki::NodeKey,
    renewal: watch::Sender<Instant>,
}

impl LocalMember {
    pub(super) fn issue(&self, material: &pki::Material, now: i64) -> Result<()> {
        let cert = material
            .ca
            .issue(&self.key, now)
            .context("issuing local member certificate")?;
        persist(&self.dir.join("cert.pem"), &cert.certificate_pem)?;
        persist(&self.dir.join("ca.pem"), &cert.ca_pem)?;

        // Restart two weeks before the active listener certificate expires.
        let leaf = openssl::x509::X509::from_pem(&material.primary_certificate)?;
        let until = openssl::asn1::Asn1Time::from_unix(now / 1000)?.diff(leaf.not_after())?;
        let days = (until.days - 14).max(0) as u64;
        self.renewal
            .send_replace(Instant::now() + Duration::from_secs(days * 86_400));
        Ok(())
    }
}

/// The points this machine still holds a share of and may hold, and the
/// pairs it has lost its part of. The custodian of the leader and any other holder join
/// again after the start, from another holder or from the root.
fn inventory(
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

pub(super) fn attach(
    options: &Options,
    log: &Appender,
    host: &mut LocalHost,
    found: Option<impl FnOnce() -> Result<RootBundle>>,
) -> Result<(TenantConfig, watch::Receiver<Instant>)> {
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
            let seed = Seed::generate().context("generating the node seed")?;
            let ca = pki::Authority::generate("opendeploy-cluster", host.now())
                .context("generating cluster certificates")?;
            let founding = control::Founding {
                bundle,
                leader: seed.principal_key(),
                standbys: vec![],
                leader_entitlement: Some(vec![
                    Selector::AllSpaces(AllSpaces {}),
                    Selector::ExactScope(ExactScope {
                        scope: Scope::Ingress.into(),
                    }),
                ]),
                verification: VerificationPolicy {
                    write_trust: options.write_trust.unwrap_or(WriteTrust::VerifiedWrites),
                    worker_minimum: VerificationLevel::Projection,
                    custodian_minimum: VerificationLevel::Redacted,
                },
                cluster_ca_fingerprint: pki::fingerprint(&ca.certificate)
                    .context("invalid cluster CA")?,
                nonce,
            };
            let founded = control::genesis(&founding.changes(), &[])
                .context("the root bundle founds no cluster")?;
            let tenant = founded.cluster_id;
            created = Some((seed, founding, founded, ca));
            tenant
        }
        [id] => *id,
        _ => bail!("self-hosted primary requires one tenant, use restore --tenant"),
    };
    if !new {
        check_format(log, id)?;
    }
    let path = data.join(format!("{}.mat", hex::encode(id)));
    let page = PageSize::new(16384).unwrap();
    let mut engine = if path.exists() {
        Engine::open(&path, page)?
    } else {
        Engine::create(&path, page)?
    };
    engine.recover_controlled(&log.reader, id)?;
    let position = engine.control();
    if position.is_some_and(|p| p.state.verification.value.write_trust == WriteTrust::TrustedLeader)
    {
        host.trusted_anchor = engine.block_reference();
    }
    let (node_id, epoch) = match position {
        Some(p) => (
            engine.leader_node(),
            u64::from(control::leadership_epoch(&p.state)),
        ),
        None => (1, 1),
    };
    let mut creation = None;
    let key_file = data.join(Seed::FILE);
    // Only an installation that never reached its first block may leave
    // a seed and a local store behind. The marker holds no key.
    let pending = data.join("founding");
    let custody = data.join("custody");
    let node_keys = if new {
        ensure!(
            !key_file.exists() || pending.try_exists()?,
            "missing log for existing key material"
        );
        let (seed, founding, founded, ca) = created.unwrap();
        creation = Some((founding, founded, ca));
        persist(&pending, b"")?;
        if custody.try_exists()? {
            fs::remove_dir_all(&custody)?;
        }
        persist(&key_file, &seed.file().0)?;
        NodeKeys::new(seed, options.custody.unwrap_or(CustodySuite::Standard))
    } else {
        let seed = fs::read(&key_file)
            .context("missing node.seed, run opendeploy-node root replace-leader-identity")?;
        NodeKeys::new(
            Seed::from_file(&seed).context("invalid node.seed")?,
            engine.custody_suite()?,
        )
    };
    ensure!(
        options.custody.is_none_or(|suite| suite == node_keys.suite),
        "the custody suite is fixed at cluster creation"
    );
    if let Some(p) = position {
        ensure!(
            control::leader(&p.state).signing_key == node_keys.seed().principal_key(),
            "local machine is not the authorised leader"
        );
    }
    node_keys.attach_store(&custody)?;
    ensure!(
        new || node_keys.holds_guard(&engine.guard_key()?),
        "node.seed does not open the guard key of this cluster"
    );
    let member = local_member(&node_keys)?;
    host.vault.unlock(node_keys);
    let node_keys = host.vault.current().unwrap();
    let now = host.now();
    let day = 86_400_000;
    let missing = if new {
        vec![]
    } else {
        let (live, missing) = inventory(&engine, &node_keys)?;
        node_keys.sweep(&live)?;
        missing
    };
    // A replacement clears the inventory the previous machine reported.
    let unreported = !new
        && engine
            .latest::<Node>(node_id)?
            .and_then(|row| row.value)
            .is_some_and(|n| n.redacted.reported.key_material.is_none());
    let renew = !new && !enrollment::load(&engine, id, host).is_ok_and(|m| m.valid(now + 30 * day));
    if new || renew || unreported || !missing.is_empty() {
        let mut writer = Committer::new(log.clone());
        writer.attach(id, engine, |id, b| host.verify(id, b))?;
        let root = if new {
            let (founding, founded, ca) = creation.unwrap();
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
                ca,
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
                } else if renew {
                    enrollment::renew_primary(engine, id, host)?;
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
        engine = Engine::open(path, page)?;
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
    let material = enrollment::load(&engine, id, host)?;
    let state = &engine.control().expect("a founded cluster").state;
    ensure!(
        pki::fingerprint(&material.ca.certificate)
            == Some(state.cluster_identity.value.cluster_ca_fingerprint),
        "cluster CA conflicts with the control state"
    );
    let node = engine
        .latest::<Node>(node_id)?
        .and_then(|row| row.value)
        .context("missing primary")?;
    ensure!(
        node.unredacted.reported.tls_key_fingerprint == member.fingerprint,
        "primary identity mismatch"
    );
    // The agent of this node reads the feed over the cluster listener, as
    // the agent of any other node does.
    let dir = data.join("member");
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&dir)?;
    let (renewal, deadline) = watch::channel(Instant::now());
    let local = LocalMember {
        key: pki::NodeKey::from_request(&member.request).context("invalid local CSR")?,
        dir,
        renewal,
    };
    local.issue(&material, now)?;
    persist(&local.dir.join("node.id"), node_id.to_string().as_bytes())?;
    host.member = Some(local);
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
    Ok((tenant, deadline))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_ca_preserves_the_local_node_and_resets_renewal() -> Result<()> {
        let now = 1_800_000_000_000;
        let old = pki::Material::generate(&[1; 32], now - 90 * 86_400_000).unwrap();
        let fresh = pki::Material::generate(&[1; 32], now).unwrap();
        let machine = pki::Secondary::generate().unwrap();
        let dir = tempfile::tempdir()?;
        let (renewal, mut deadline) = watch::channel(Instant::now());
        let local = LocalMember {
            dir: dir.path().to_owned(),
            key: pki::NodeKey::from_request(&machine.request).unwrap(),
            renewal,
        };
        local.issue(&old, now)?;
        let first = *deadline.borrow_and_update();
        local.issue(&fresh, now)?;
        assert!(*deadline.borrow_and_update() > first + Duration::from_secs(89 * 86_400));
        let ca = fs::read(local.dir.join("ca.pem"))?;
        let cert = fs::read(local.dir.join("cert.pem"))?;
        assert_eq!(ca, fresh.ca.certificate);
        assert_eq!(
            pki::NodeKey::from_peer(&ca, &cert, now)
                .unwrap()
                .fingerprint(),
            &machine.fingerprint
        );
        assert!(pki::NodeKey::from_peer(&old.ca.certificate, &cert, now).is_none());
        Ok(())
    }
    /// A leader that stopped between a decision and the removal of the keys
    /// that the decision takes from it removes them at its next start.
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
        let (tenant, _) = attach(&options, &log, &mut host, Some(found))?;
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
