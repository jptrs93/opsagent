//! Startup and recovery use the same log and committer as normal writes.
use crate::{LocalHost, Options, genesis};
use anyhow::{Context, Result, bail, ensure};
use application::local::persist;
use blocklog::{Appender, Log};
use datamodel::entities::core::{Node, PositiveU32};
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
    let key = PKey::hmac(&master.local_file().0)?;
    let mut mac = Signer::new(MessageDigest::sha256(), &key)?;
    mac.update(b"opendeploy:primary-local-member:v1")?;
    let seed = Credential(mac.sign_to_vec()?);
    let pair = PKey::private_key_from_raw_bytes(&seed.0, Id::ED25519)?;
    pki::Secondary::from_key(Credential(pair.private_key_to_pem_pkcs8()?))
        .context("member identity")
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
    let id = match tenants.as_slice() {
        [] => {
            let mut id = [0; 32];
            getrandom::fill(&mut id)
                .map_err(|_| anyhow::anyhow!("cannot generate tenant identity"))?;
            id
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
    engine.recover_log(&log.reader, id, |id, b| host.verify(id, b))?;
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
    let master = if new {
        ensure!(
            !key_file.exists() && options.root_key_file.is_none(),
            "missing log for existing key material"
        );
        Master::generate(PositiveU32(1)).map_err(|_| anyhow::anyhow!("cannot generate master"))?
    } else if let Some(proof) = proof.as_ref().or(pending_code.as_ref()) {
        engine
            .root_records()?
            .iter()
            .find_map(|root| Master::recover(root, proof))
            .context("root key refused")?
    } else {
        Master::from_local_file(Credential(
            fs::read(&key_file).context("missing master.key, recover with --root-key-file")?,
        ))
        .context("invalid master.key")?
    };
    let member = local_member(&master)?;
    host.vault.unlock(master);
    let master = host.vault.current().unwrap();
    let now = host.now();
    let epoch = engine.head().map_or(1, |head| head.epoch);
    let mut root_code = pending_code;
    let day = 86_400_000;
    if new || !enrollment::load(&engine, id, host).is_ok_and(|m| m.valid(now + 30 * day)) {
        let mut writer = Committer::new(log.clone());
        writer.attach(id, engine, |id, b| host.verify(id, b))?;
        let root = if new {
            let (mut root, code) = master.wrap().context("wrapping root")?;
            root.id = 1;
            persist(&pending, &code.0)?;
            root_code = Some(code);
            Some(root)
        } else {
            None
        };
        writer.run(
            id,
            |engine| {
                engine.start_primary(1, epoch, now)?;
                if let Some(root) = root {
                    genesis::provision(
                        engine,
                        id,
                        host,
                        options,
                        root,
                        member.identifier.clone(),
                        now,
                    )
                } else {
                    enrollment::renew_primary(engine, id, host)
                }
            },
            |p| host.sign(id, p),
        )?;
        writer.wait()?.context("no startup block")?;
        writer.detach(&id).close()?;
        engine = Engine::open(path, page)?;
    }
    let material = enrollment::load(&engine, id, host)?;
    // Restart two weeks before expiry to renew with the same CA and node key.
    let leaf = openssl::x509::X509::from_pem(&material.primary_certificate)?;
    let until = openssl::asn1::Asn1Time::from_unix(now / 1000)?.diff(leaf.not_after())?;
    let renew_in = Duration::from_secs((until.days - 14) as u64 * 86_400);
    let node = engine
        .latest::<Node>(1)?
        .and_then(|row| row.value)
        .context("missing primary")?;
    ensure!(
        node.reported.identifier == member.identifier,
        "primary identity mismatch"
    );
    if root_code.is_some() || proof.is_some() {
        persist(&key_file, &master.local_file().0)?;
    }
    let local_worker = node
        .operator
        .roles
        .contains(&datamodel::entities::core::NodeRole::Secondary);
    ensure!(
        local_worker == options.local_worker,
        "local worker role differs from the installed cluster"
    );
    if local_worker {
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
        persist(&dir.join("node.id"), b"1")?;
    }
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
        primary: Primary { node: 1, epoch },
    };
    Ok((tenant, renew_in))
}
