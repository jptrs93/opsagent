//! Offline assisted recovery. Private recovery keys are inputs to this
//! process only. The machine keeps only material it is entitled to hold.
use super::*;
use client::root::{Purpose, recovery_key};
use custody::RecoverySecret;
use datamodel::{
    control::{RecipientEntry, WrappingScheme},
    custody::Scope,
    wire::ControlSequence,
};
use std::collections::BTreeMap;

/// Import any missing local material without changing the identity or
/// rotating a key. A later run can supply a different recovery key.
pub fn unlock_leader(
    data: &Path,
    id: TenantId,
    phrase_file: Option<&Path>,
    custody_file: Option<&Path>,
    guard_file: Option<&Path>,
) -> Result<()> {
    ensure!(
        !interrupted(data)?,
        "finish the interrupted leader replacement first"
    );
    ensure!(data.join("writer.lock").try_exists()?, "no block log");
    let mut keys = Vec::new();
    if let Some(file) = phrase_file {
        let root = RootKeys::of(&phrase(file)?);
        keys.extend([root.custody, root.guard]);
    }
    for (path, purpose, scheme) in [
        (custody_file, Purpose::Custody, WrappingScheme::HpkeX25519),
        (guard_file, Purpose::Guard, WrappingScheme::MlKem768X25519),
    ] {
        if let Some(path) = path {
            let bytes = Credential(fs::read(path)?);
            let secret =
                recovery_key(purpose, &bytes.0).context("expected a recovery key or phrase")?;
            keys.push(RecoverySecret::new(scheme, secret));
        }
    }
    ensure!(
        !keys.is_empty(),
        "supply a recovery phrase or recipient key"
    );
    let (log, writer) = open_log(data)?;
    let result = (|| -> Result<()> {
        ensure!(
            log.reader.tenants() == [id],
            "expected the trusted cluster alone"
        );
        check_format(&log, id)?;
        let state = data.join("unlock.mat");
        remove(&state)?;
        let mut engine = Engine::create(&state, PageSize::new(16384).unwrap())?;
        engine.recover_controlled(&log.reader, id)?;
        let vault = previous(
            data,
            &engine,
            &engine.control().context("missing control")?.state,
        )?
        .context("this machine does not hold the keys of the leader")?;
        let engine = install(
            &log,
            engine,
            &vault,
            &keys.iter().collect::<Vec<_>>(),
            false,
        )?;
        engine.close()?;
        remove(&state)?;
        Ok(())
    })();
    drop(log);
    writer
        .join()
        .map_err(|_| anyhow::anyhow!("log appender failed"))?;
    result
}

type Recipients<'a> = BTreeMap<(u32, u32), (RecipientEntry, &'a RecoverySecret)>;

fn recipients<'a>(
    engine: &Engine,
    id: TenantId,
    keys: &[&'a RecoverySecret],
) -> Result<Recipients<'a>> {
    let mut found = BTreeMap::new();
    if keys.is_empty() {
        return Ok(found);
    }
    let public: Vec<_> = keys.iter().map(|&k| (k.wrapping_key(), k)).collect();
    let sequence = ControlSequence {
        first: datamodel::control::EntityVersion(1),
        checkpoint: None,
        writes: engine.control_sequence(0)?,
    };
    control::sequence::verify(
        Some(&id),
        None,
        &sequence,
        vault::verify_control_key,
        |at| {
            for entry in &at.state.wrapping_recipients {
                if let Some((_, key)) = public.iter().find(|(p, _)| *p == entry.value.wrapping_key)
                {
                    found.insert((entry.value.id, entry.version.0), (entry.clone(), *key));
                }
            }
        },
    )
    .map_err(anyhow::Error::from_boxed)?;
    Ok(found)
}

fn reference(r: &WrappingKeyRef) -> (u32, u32) {
    (r.recipient_id, r.version.0)
}

fn by_material<T>(copies: Vec<T>, id: impl Fn(&T) -> u64) -> BTreeMap<u64, Vec<T>> {
    let mut grouped = BTreeMap::new();
    for copy in copies {
        grouped.entry(id(&copy)).or_insert_with(Vec::new).push(copy);
    }
    grouped
}

pub(super) fn install(
    log: &Appender,
    engine: Engine,
    vault: &NodeKeys,
    keys: &[&RecoverySecret],
    lost: bool,
) -> Result<Engine> {
    let current = engine.control().context("missing control")?.clone();
    let id = current.cluster_id;
    let principal = control::leader(&current.state);
    ensure!(
        principal.keys.signing_key == vault.machine_keys().principal_key()
            && principal.keys.tls_key_fingerprint == Some(local_member(vault)?.fingerprint),
        "machine identity does not match the accepted leader"
    );
    let epoch = u64::from(control::leadership_epoch(&current.state));
    let route = engine.leader_route();
    let now = i64::try_from(SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis())?;
    let recipients = recipients(&engine, id, keys)?;
    ensure!(
        lost || !recipients.is_empty(),
        "no supplied key matches a recovery recipient in this history"
    );
    let mut writer = Committer::new(log.clone());
    writer.attach(id, engine, |_, _| Ok(()))?;
    let engine = writer.ready(&id).unwrap();
    let mut joins = vec![];
    let mut unavailable = vec![];
    let mut opened = 0;
    let guards = by_material(engine.records::<GuardKeyRecovery>()?, |c| {
        c.unredacted.guard_key_id
    });
    for guard in engine.records::<GuardKey>()? {
        if guard.commitment.is_none() || vault.holds_guard(&guard) {
            continue;
        }
        let material = guards
            .get(&guard.id)
            .into_iter()
            .flatten()
            .find_map(|copy| {
                let (entry, key) = recipients.get(&reference(&copy.unredacted.recipient))?;
                key.open_guard_copy(entry, &id, &guard, copy)
            });
        if let Some(material) = material {
            ensure!(
                vault.keep_guard(&guard, &material)?,
                "guard commitment mismatch"
            );
            opened += 1;
        } else {
            unavailable.push(format!("guard {}", guard.id));
        }
    }
    let copies = by_material(engine.records::<CustodialKeyRecovery>()?, |c| {
        c.unredacted.key_id
    });
    let mut pending = None;
    for key in engine.records::<CustodialKey>()? {
        let Some(point) = key.public_key() else {
            if key.scope() == Scope::Leader {
                pending = Some(key);
            }
            continue;
        };
        if !control::may_hold(&current.state, principal.id, &key.scope.kind) {
            continue;
        }
        if let Scope::Space(space) = key.scope()
            && engine
                .latest::<Space>(space.0)?
                .and_then(|s| s.value)
                .is_none()
        {
            continue;
        }
        let holder = if key.scope() == Scope::Leader {
            Holder::LeaderAndStandbys
        } else {
            Holder::Entitlement(
                control::entitlement(&current.state, principal.id)
                    .unwrap()
                    .value
                    .id,
            )
        };
        if vault.suite == CustodySuite::Standard && vault.share(point).is_some() {
            continue;
        }
        if let Some(pair) = engine.custody_pair(key.id, holder)?
            && vault.share(pair.leader_point).is_some()
            && vault.share(pair.custodian_point).is_some()
        {
            continue;
        }
        let context = CustodyKeyContext {
            cluster: id,
            suite: vault.suite,
            key,
        };
        let material = copies
            .get(&context.key.id)
            .into_iter()
            .flatten()
            .find_map(|copy| {
                let (entry, secret) = recipients.get(&reference(&copy.unredacted.recipient))?;
                secret.open_key_copy(entry, &context, copy)
            });
        let Some((share, other)) = material else {
            unavailable.push(format!("custodial key {}", context.key.id));
            continue;
        };
        if let Some(other) = other {
            let (held, leader) = share
                .refresh(other)
                .context("refreshing recovered shares")?;
            let pair = leader
                .initial_record(&held, &context, holder, current.control_head)
                .context("proving recovered shares")?;
            vault.keep(held)?;
            vault.keep(leader)?;
            joins.push((holder, context.key, pair));
        } else {
            vault.keep(share)?;
        }
        opened += 1;
    }
    // A crash before publication leaves only unpublished local files.
    // After publication the established versions and pairs suppress retries.
    let guard = if lost {
        engine.pending_guard_key()?
    } else {
        None
    };
    let fresh = guard
        .map(|g| -> Result<_> {
            let commitment = vault.generate_guard(g.version)?;
            let copy = vault
                .guard_copy(&id, g.version, control::guard_recipient(&current.state))
                .context("sealing the new guard key")?;
            Ok((g.id, commitment, copy))
        })
        .transpose()?;
    writer.run(
        id,
        |engine| {
            engine.start_primary(route, epoch, now)?;
            if let Some((guard, commitment, copy)) = fresh {
                engine.establish_guard_key(now, guard, commitment, copy)?;
            }
            if lost && let Some(key) = pending {
                runtime::leader::mint(engine, id, vault, &current, key, now)?;
            }
            for (holder, key, pair) in joins {
                engine.acquire_custody(now, route, holder, key, None, Some(pair))?;
            }
            runtime::report_inventory(engine, id, vault, now)
        },
        |proposal| {
            Ok(NonEmptyBytes(
                vault
                    .signer()
                    .sign(&proposal.seal_digest(&id))
                    .as_ref()
                    .to_vec(),
            ))
        },
    )?;
    writer.wait()?;
    let engine = writer.detach(&id);
    if !vault.holds_guard(&engine.guard_key()?) {
        ensure!(!lost, "the new guard key is unavailable");
        println!("The current guard key must be recovered before starting the service");
    }
    println!("Recovered {opened} keys from local recovery inputs");
    if !unavailable.is_empty() {
        println!(
            "Still unavailable locally: {}. Run root unlock-leader with the corresponding recovery keys",
            unavailable.join(", ")
        );
    }
    Ok(engine)
}
