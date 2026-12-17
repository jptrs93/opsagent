//! Startup and recovery use the same log and committer as normal writes.
use crate::{LocalHost, Options, genesis};
use anyhow::{Context, Result, bail, ensure};
use application::local::persist;
use blocklog::{Appender, Log};
use datamodel::entities::core::{
    CustodialKey, CustodianPair, CustodySuite, Node, PositiveU32, SecretKeyslot, SystemConfig,
};
use engine::{Committer, Engine};
use matstate::PageSize;
use openssl::{
    hash::MessageDigest,
    pkey::{Id, PKey},
    sign::Signer,
};
use runtime::{Credential, Host, Primary, TenantConfig, enrollment, pki, vault::Master};
use std::{fs, os::unix::fs::DirBuilderExt, thread::JoinHandle, time::Duration};

pub(super) fn open_log(options: &Options) -> Result<(Appender, JoinHandle<()>)> {
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&options.data)?;
    Ok(Log::open(&options.data, 128 << 20)?.start(4 << 20)?)
}

// A distinct local member key survives a disaster restore with just the
// original master secret. The worker receives no CA or server private key.
fn local_member(master: &Master) -> Result<pki::Secondary> {
    let key = PKey::hmac(&master.member_seed().0)?;
    let mut mac = Signer::new(MessageDigest::sha256(), &key)?;
    mac.update(b"opendeploy:primary-local-member:v1")?;
    let seed = Credential(mac.sign_to_vec()?);
    let pair = PKey::private_key_from_raw_bytes(&seed.0, Id::ED25519)?;
    pki::Secondary::from_key(Credential(pair.private_key_to_pem_pkcs8()?))
        .context("member identity")
}

/// The first holder has no independent upstream. Losing its material
/// requires root recovery. Other holders can establish fresh pairs.
fn inventory(
    engine: &Engine,
    node_id: u64,
    master: &Master,
) -> Result<(std::collections::BTreeSet<[u8; 32]>, Vec<u64>)> {
    let mut live = std::collections::BTreeSet::new();
    let mut missing = vec![];
    match master.suite {
        CustodySuite::Standard => {
            for k in engine.records::<CustodialKey>()? {
                if let Some(p) = k.public_key() {
                    live.insert(p);
                }
            }
        }
        CustodySuite::Tdh2a => {
            let local = engine
                .assignment(node_id)?
                .context("missing primary assignment")?;
            for pair in engine.records::<CustodianPair>()? {
                if pair.assignment_id == local.id {
                    live.insert(pair.custodian_point);
                } else if master.share(pair.primary_point).is_none() {
                    missing.push(pair.id);
                    continue;
                }
                live.insert(pair.primary_point);
            }
        }
    }
    ensure!(
        live.iter().all(|&p| master.share(p).is_some()),
        "missing primary custody material, recover with --root-key-file"
    );
    Ok((live, missing))
}

pub(super) fn attach(
    options: &Options,
    log: &Appender,
    host: &mut LocalHost,
    installing: bool,
) -> Result<(TenantConfig, Duration)> {
    let data = &options.data;
    let tenants = log.reader.tenants();
    let new = tenants.is_empty();
    ensure!(
        installing || !new,
        "primary log is empty, initialize or restore the cluster first"
    );
    let mut founding = None;
    let id = match tenants.as_slice() {
        [] => {
            let mut id = [0; 32];
            getrandom::fill(&mut id)
                .map_err(|_| anyhow::anyhow!("cannot generate tenant identity"))?;
            let master = Master::generate(
                PositiveU32(1),
                options.custody.unwrap_or(CustodySuite::Standard),
            )
            .map_err(|_| anyhow::anyhow!("cannot generate master"))?;
            let code = Master::generate_code().context("generating root")?;
            let root = Master::derive_root(1, &code).context("deriving root")?;
            let record = genesis::control(
                &master,
                &code,
                id,
                &root.root,
                options
                    .write_trust
                    .unwrap_or(datamodel::entities::core::WriteTrust::VerifiedWrites),
            );
            let tenant = record.statement.digest();
            founding = Some((master, record, code, root));
            tenant
        }
        [id] => *id,
        _ => bail!("self-hosted primary requires one tenant, use restore --tenant"),
    };
    let path = data.join(format!("{}.mat", hex::encode(id)));
    let page = PageSize::new(16384).unwrap();
    let mut engine = if path.exists() {
        Engine::open(&path, page)?
    } else {
        Engine::create(&path, page)?
    };
    engine.recover_history(&log.reader, id, options.control_verification)?;
    let control = engine.control()?;
    if control.as_ref().is_some_and(|c| {
        c.statement.policy.write_trust == datamodel::entities::core::WriteTrust::TrustedPrimary
    }) {
        host.trusted_anchor = engine.block_reference();
    }
    let node_id = control.as_ref().map_or(1, |r| r.statement.leader.node_id);
    let mut creation = None;
    let key_file = data.join("master.key");
    // A crash after the genesis sync must not strand a cluster whose
    // operator has never received its first root key.
    let pending = data.join("first-start.key");
    let pending_code = if !new && pending.try_exists()? {
        Some(Credential(fs::read(&pending)?))
    } else {
        None
    };
    let mut proof = options
        .root_key_file
        .as_ref()
        .map(fs::read)
        .transpose()?
        .map(Credential);
    if let Some(proof) = &mut proof {
        proof.0.truncate(proof.0.trim_ascii_end().len());
    }
    let replacing = !new && (proof.is_some() || pending_code.is_some());
    let mut restored_pairs = vec![];
    let master = if new {
        ensure!(
            !key_file.exists() && options.root_key_file.is_none(),
            "missing log for existing key material"
        );
        let (master, control, code, root) = founding.unwrap();
        creation = Some((control, code, root));
        master
    } else {
        let suite = engine
            .latest::<SystemConfig>(1)?
            .and_then(|v| v.value)
            .context("missing cluster settings")?
            .unredacted
            .custody_suite;
        if let Some(proof) = proof.as_ref().or(pending_code.as_ref()) {
            let root = engine
                .root_records()?
                .pop()
                .context("missing recovery root")?;
            let copies = engine.recovery_copies(root)?;
            let assignment = engine
                .assignment(node_id)?
                .context("missing primary assignment")?;
            let (master, pairs) = Master::restore(
                id,
                suite,
                &copies,
                proof,
                &engine.records::<CustodialKey>()?,
                &assignment,
            )
            .context("root key refused")?;
            restored_pairs = pairs;
            master
        } else {
            let machine = Credential(
                fs::read(&key_file).context("missing master.key, recover with --root-key-file")?,
            );
            Master::from_machine(
                id,
                suite,
                node_id,
                &machine,
                &engine.records::<SecretKeyslot>()?,
            )
            .context("invalid master.key")?
        }
    };
    ensure!(
        options.custody.is_none_or(|suite| suite == master.suite),
        "the custody suite is fixed at cluster creation"
    );
    master.attach_store(&data.join("custody"))?;
    if let Some(record) = control {
        ensure!(
            record.statement.leader.signing_public_key == master.signing_public_key(),
            "local machine is not the authorised leader"
        );
    }
    let member = local_member(&master)?;
    host.vault.unlock(master);
    let master = host.vault.current().unwrap();
    let now = host.now();
    let epoch = engine.head().map_or(1, |head| head.epoch);
    let mut root_code = pending_code;
    let day = 86_400_000;
    let missing = if new || replacing {
        vec![]
    } else {
        let (live, missing) = inventory(&engine, node_id, &master)?;
        master.sweep(&live)?;
        missing
    };
    let renew = !new && !enrollment::load(&engine, id, host).is_ok_and(|m| m.valid(now + 30 * day));
    if new || replacing || renew || !missing.is_empty() {
        let mut writer = Committer::new(log.clone());
        writer.attach(id, engine, |id, b| host.verify(id, b))?;
        let root = if new {
            let (control, code, initial) = creation.unwrap();
            let root = initial.wrap(&master, id).context("wrapping root")?;
            persist(&pending, &code.0)?;
            root_code = Some(code);
            Some((root, control))
        } else {
            None
        };
        writer.run(
            id,
            |engine| {
                engine.start_primary(node_id, epoch, now)?;
                if let Some((root, control)) = root {
                    genesis::provision(
                        engine,
                        host,
                        options,
                        root,
                        control,
                        member.identifier.clone(),
                        now,
                    )?;
                } else if renew {
                    enrollment::renew_primary(engine, id, host)?;
                }
                if new || replacing {
                    if !restored_pairs.is_empty() {
                        engine.restore_pairs(now, restored_pairs)?;
                    }
                    engine.install_machine_slots(
                        now,
                        master
                            .machine_slots(id, node_id)
                            .ok_or(engine::Error::Unavailable)?,
                    )?;
                }
                if !missing.is_empty() {
                    engine.retire_pairs(now, &missing)?;
                }
                engine.report_inventory(now, |keys, pairs, slots| {
                    master.inventory(node_id, keys, pairs, slots)
                })?;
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
    let material = enrollment::load(&engine, id, host)?;
    // Restart two weeks before expiry to renew with the same CA and node key.
    let leaf = openssl::x509::X509::from_pem(&material.primary_certificate)?;
    let until = openssl::asn1::Asn1Time::from_unix(now / 1000)?.diff(leaf.not_after())?;
    let renew_in = Duration::from_secs((until.days - 14) as u64 * 86_400);
    let node = engine
        .latest::<Node>(node_id)?
        .and_then(|row| row.value)
        .context("missing primary")?;
    ensure!(
        node.unredacted.reported.identifier == member.identifier,
        "primary identity mismatch"
    );
    if root_code.is_some() || proof.is_some() {
        persist(&key_file, &master.local_file().0)?;
        if replacing {
            let (live, _) = inventory(&engine, node_id, &master)?;
            master.sweep(&live)?;
        }
    }
    // The agent of this node reads the feed over the cluster listener, as
    // the agent of any other node does.
    let dir = data.join("member");
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&dir)?;
    let csr = pki::NodeKey::from_request(&member.request).context("invalid local CSR")?;
    let cert = material
        .ca
        .issue(&csr, now)
        .context("issuing local member certificate")?;
    persist(&dir.join("ca.pem"), &cert.ca_pem)?;
    persist(&dir.join("key.pem"), &member.key.0)?;
    persist(&dir.join("cert.pem"), &cert.certificate_pem)?;
    persist(&dir.join("node.id"), node_id.to_string().as_bytes())?;
    if let Some(code) = root_code.filter(|_| installing) {
        use std::io::Write;
        let mut stdout = std::io::stdout().lock();
        writeln!(stdout, "Root key: {}", std::str::from_utf8(&code.0)?)?;
        stdout.flush()?;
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
    Ok((tenant, renew_in))
}
