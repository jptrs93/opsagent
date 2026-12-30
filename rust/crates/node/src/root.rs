//! The commands of a holder of root keys. The phrase stays on the holder's
//! device. Only public keys, signatures and encrypted copies travel.
mod propose;
mod recovery;
mod replace;
mod status;

use anyhow::{Context, Result, ensure};
use application::local::persist;
use auth::credentials::Credential;
use clap::{Args, Subcommand};
use client::{
    Client,
    root::{
        Operator, Phrase, RootKeys, SignerFile, Verified, bundle_digest, bundle_of, decision_file,
        principal_key, read_file, report::Stated, sign_bundle, sign_decision, sign_writes,
        signing_key, submit_decision, submit_writes, verify, verify_bundle, write_file,
    },
    websocket,
};
use datamodel::{
    Record,
    control::{EntityVersion, SignatureScheme, SigningKey},
    entities::core::{RootBundle, RootBundleFile},
    wire::{CheckpointPin, ControlSequence},
};
use ring::signature::Ed25519KeyPair;
use std::{
    fs,
    io::{self, BufRead, IsTerminal, Write},
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};
use url::Url;

type Digest = [u8; 32];

fn digest(text: &str) -> Result<Digest> {
    hex::decode(text)?
        .try_into()
        .ok()
        .context("expected 64 hex digits")
}

fn checkpoint(text: &str) -> Result<CheckpointPin> {
    let (seq, hash) = text.split_once(':').context("expected SEQ:HEX")?;
    Ok(CheckpointPin {
        control_seq: EntityVersion(seq.parse()?),
        digest: digest(hash)?,
    })
}

fn public_key(text: &str) -> Result<SigningKey> {
    Ok(SigningKey {
        scheme: SignatureScheme::Ed25519,
        public_key: digest(text)?.to_vec(),
    })
}

#[derive(Args)]
pub(super) struct Target {
    /// Public tunnel URL, e.g. wss://cluster.example.com/tunnel.
    #[arg(long)]
    url: Url,
    /// Independently verified 64-digit hex cluster ID.
    #[arg(long, value_parser = digest)]
    trusted_genesis: Digest,
}

#[derive(Args)]
struct Connection {
    #[command(flatten)]
    target: Target,
    /// An independently verified control checkpoint as SEQ:HEX. Control is
    /// then verified from the checkpoint in place of genesis.
    #[arg(long, value_parser = checkpoint)]
    trusted_checkpoint: Option<CheckpointPin>,
}

#[derive(Args)]
pub(super) struct Root {
    #[command(flatten)]
    connection: Connection,
    /// The 24 words of a signer of the root, in a file on this device.
    #[arg(long)]
    phrase_file: PathBuf,
}

#[derive(Args)]
pub(super) struct Author {
    #[command(flatten)]
    connection: Connection,
    /// The 24 words of a signer of the root, in a file on this device.
    #[arg(long, required_unless_present_any = ["key_file","node_data"], conflicts_with_all = ["key_file","node_data"])]
    phrase_file: Option<PathBuf>,
    /// File containing the 32-byte signing seed of a control principal.
    #[arg(long, conflicts_with = "node_data")]
    key_file: Option<PathBuf>,
    /// Sign locally with the participant key in this node's data directory.
    #[arg(long)]
    node_data: Option<PathBuf>,
    /// Use a saved sequence from root status --control-out instead of
    /// retrieving signed control history from the public endpoint.
    #[arg(long)]
    control: Option<PathBuf>,
}

enum Signer {
    Root(Operator),
    Other {
        target: Target,
        key: Arc<Ed25519KeyPair>,
        position: Box<Verified>,
    },
}

impl Signer {
    async fn position(&self) -> Result<Verified> {
        match self {
            Self::Root(operator) => Ok(operator.inventory().await?.position),
            Self::Other { position, .. } => Ok((**position).clone()),
        }
    }

    /// The position, and what the leader states about the entities that the
    /// file names by ID.
    async fn reads(&self, file: &SignerFile) -> Result<(Verified, Stated)> {
        let (Self::Root(operator), SignerFile::Writes(writes)) = (self, file) else {
            return Ok((self.position().await?, Stated::default()));
        };
        let inventory = operator.inventory().await?;
        let stated = operator.stated(&inventory, writes).await?;
        Ok((inventory.position, stated))
    }

    fn key(&self) -> &Arc<Ed25519KeyPair> {
        match self {
            Self::Root(operator) => &operator.keys.signing,
            Self::Other { key, .. } => key,
        }
    }

    async fn client(&self) -> Result<Client> {
        match self {
            Self::Root(operator) => Ok(operator.client.clone()),
            Self::Other { target, .. } => connect(target).await,
        }
    }
}

#[derive(Subcommand)]
pub(super) enum Action {
    /// Initialise the local participant and print its public signing key and TLS pin.
    PrepareParticipant {
        #[arg(long)]
        data: PathBuf,
    },
    /// Publish this participant’s routes directly to the leader.
    /// Omit all addresses to withdraw a previous advertisement.
    Advertise {
        #[arg(long)]
        data: PathBuf,
        #[arg(long, value_parser = digest)]
        trusted_genesis: Digest,
        /// Verified control sequence exported by root status.
        #[arg(long)]
        control: PathBuf,
        #[arg(long)]
        cluster_addr: String,
        /// Public web origin. May be repeated.
        #[arg(long)]
        public: Vec<String>,
        /// Member address with port. May be repeated.
        #[arg(long)]
        member: Vec<String>,
    },
    /// Stage new signing and TLS keys for a non-leader participant.
    PrepareIdentity {
        #[arg(long)]
        data: PathBuf,
        #[arg(long)]
        out: PathBuf,
    },
    /// Write a replacement node.keys with only the TLS key changed.
    /// Install it after the transport decision commits and restart the node.
    PrepareTransport {
        #[arg(long)]
        data: PathBuf,
        #[arg(long)]
        out: PathBuf,
    },
    /// Make the root of a new cluster on this device: a phrase of 24 words
    /// and the bundle file of its public keys for the installer. With
    /// --signer the root has several signers, and each other signer adds
    /// its signature with root sign-bundle.
    Create {
        /// New file for the phrase. Never overwritten. Without it the
        /// phrase is printed once.
        #[arg(long)]
        phrase_file: Option<PathBuf>,
        /// New file for the bundle. Never overwritten.
        #[arg(long)]
        bundle: PathBuf,
        /// The signing key of another signer, as its root key prints it.
        /// The signer of this phrase is signer 1 and the others follow in
        /// the order given.
        #[arg(long = "signer", value_parser = public_key, requires = "threshold")]
        signers: Vec<SigningKey>,
        /// How many signers a decision of the root takes.
        #[arg(long, requires = "signers")]
        threshold: Option<u64>,
    },
    /// Print the signing key of a phrase or of a key file, for the one who
    /// makes the bundle or creates the principal.
    Key {
        /// The 24 words of a signer, in a file on this device.
        #[arg(
            long,
            required_unless_present = "key_file",
            conflicts_with = "key_file"
        )]
        phrase_file: Option<PathBuf>,
        /// The 32-byte signing key seed of a principal, in a file.
        #[arg(long)]
        key_file: Option<PathBuf>,
        /// Make a new phrase first and save it to --phrase-file, which
        /// must not exist.
        #[arg(long, requires = "phrase_file")]
        new: bool,
    },
    /// Add the signature of this phrase to a bundle file. A cluster is
    /// founded from the file once every signer has signed it.
    SignBundle {
        file: PathBuf,
        /// The 24 words of a signer of the bundle, in a file on this device.
        #[arg(long)]
        phrase_file: PathBuf,
    },
    /// Show the verified control state of the cluster, the recovery copies
    /// and the key work that is pending. With a file it shows what a
    /// decision or a write of the root changes and which signatures it
    /// still takes.
    Status {
        #[command(flatten)]
        author: Author,
        /// A decision file or a root write file.
        file: Option<PathBuf>,
        /// New file for the control sequence, for the holder of a grant
        /// or a signer that a decision adds to the root. Never overwritten.
        #[arg(long, conflicts_with = "control")]
        control_out: Option<PathBuf>,
    },
    /// Open every recovery copy with the keys of this device and say which
    /// custodial keys and guard keys they recover. Succeeds only when a copy
    /// for the current recipients opens for each of them.
    CheckRecovery {
        #[command(flatten)]
        root: Root,
        #[command(flatten)]
        held: recovery::Held,
    },
    /// Prepare a decision of the root. With --out it is saved with the
    /// signature of this device for the other signers. Without it the
    /// decision is sent to the leader at once.
    #[command(subcommand)]
    Propose(propose::Propose),
    /// Show what a decision file or a root write file changes, ask, and add
    /// the signature of this device.
    Sign {
        #[command(flatten)]
        author: Author,
        file: PathBuf,
        /// Sign without the question. Without a terminal to ask on the
        /// command signs only with this option.
        #[arg(long)]
        yes: bool,
    },
    /// Send a decision file or a root write file to the leader once it has
    /// its signatures. Takes no key. A file of several writes that stopped
    /// halfway can be sent again.
    Submit {
        #[command(flatten)]
        target: Target,
        file: PathBuf,
    },
    /// Seal the custodial keys and guard keys that have no recovery copy
    /// for the current recipients, from the earlier copies that the keys of
    /// this device open.
    RewrapRecovery(recovery::Rewrap),
    /// Delete the recovery copies of an earlier recipient version, for the
    /// keys that have a copy for the current one. The keys of this device
    /// have to open each of those current copies first.
    RetireRecoveryCopies(recovery::Retire),
    /// Give a principal with a custody entitlement the custodial keys that
    /// no connected holder can supply, from their recovery copies.
    RestoreCustody(recovery::Restore),
    /// Replace the leader’s machine keys while the service is stopped.
    /// Use the existing keys for a planned change or a verified backup
    /// and --accept-head after fencing a lost machine.
    ReplaceLeaderIdentity(replace::Replace),
    /// Open historical recovery copies on the stopped leader. Supply a
    /// phrase or recipient keys. No identity or key rotation is performed.
    UnlockLeader(replace::Unlock),
}

fn phrase(path: &Path) -> Result<Phrase> {
    let mut words =
        Credential(fs::read(path).with_context(|| format!("reading {}", path.display()))?);
    words.0.truncate(words.0.trim_ascii_end().len());
    std::str::from_utf8(&words.0)
        .ok()
        .and_then(Phrase::parse)
        .with_context(|| format!("{} does not hold a phrase of 24 words", path.display()))
}

fn seed(path: &Path) -> Result<Arc<Ed25519KeyPair>> {
    let seed = Credential(fs::read(path).with_context(|| format!("reading {}", path.display()))?);
    signing_key(&seed.0).with_context(|| format!("{} does not hold a 32-byte key", path.display()))
}

/// A new private file. It is removed again if nothing is written to it.
pub(super) struct NewFile<'a> {
    path: &'a Path,
    file: fs::File,
    written: bool,
}

impl<'a> NewFile<'a> {
    pub(super) fn create(path: &'a Path) -> Result<Self> {
        let file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(path)
            .with_context(|| format!("creating {}", path.display()))?;
        Ok(Self {
            path,
            file,
            written: false,
        })
    }

    pub(super) fn write(mut self, bytes: &[u8]) -> Result<()> {
        self.file.write_all(bytes)?;
        self.file.sync_all()?;
        let dir = self
            .path
            .parent()
            .filter(|d| !d.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        fs::File::open(dir)?.sync_all()?;
        self.written = true;
        Ok(())
    }
}

impl Drop for NewFile<'_> {
    fn drop(&mut self) {
        if !self.written {
            let _ = fs::remove_file(self.path);
        }
    }
}

pub(super) fn save(path: &Path, bytes: &[u8]) -> Result<()> {
    NewFile::create(path)?.write(bytes)
}

fn rewrite(path: &Path, bytes: &[u8]) -> Result<()> {
    persist(&std::path::absolute(path)?, bytes)
        .with_context(|| format!("writing {}", path.display()))
}

fn read(path: &Path) -> Result<String> {
    fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))
}

pub(super) fn signer_file(path: &Path) -> Result<SignerFile> {
    read_file(&read(path)?).with_context(|| format!("reading {}", path.display()))
}

fn bundle_file(path: &Path) -> Result<RootBundleFile> {
    hex::decode(read(path)?.trim())
        .ok()
        .and_then(|bytes| RootBundleFile::decode(&bytes).ok())
        .with_context(|| format!("{} is not a root bundle file", path.display()))
}

fn bundle_line(file: &RootBundleFile) -> String {
    format!("{}\n", hex::encode(file.encoded()))
}

const CONTROL: &str = "control";

pub(super) fn control_line(sequence: &ControlSequence) -> String {
    format!("{CONTROL} {}\n", hex::encode(sequence.encoded()))
}

pub(super) fn control_file(path: &Path) -> Result<ControlSequence> {
    read(path)?
        .trim()
        .strip_prefix(CONTROL)
        .and_then(|rest| hex::decode(rest.trim_start()).ok())
        .and_then(|bytes| ControlSequence::decode(&bytes).ok())
        .with_context(|| format!("{} is not a control sequence file", path.display()))
}

/// The bundle of a bundle file, once every signer has signed it.
pub(super) fn bundle(path: &Path) -> Result<RootBundle> {
    let file = bundle_file(path)?;
    verify_bundle(&file).with_context(|| format!("{} founds no cluster", path.display()))?;
    Ok(file.bundle)
}

/// The installer makes the root of a cluster that is founded without a
/// bundle file. The phrase is shown before the first block is written.
pub(super) fn generate() -> Result<RootBundle> {
    let phrase = Phrase::generate().context("generating the root phrase")?;
    let bundle = RootKeys::of(&phrase).bundle();
    println!("Root phrase: {}", *phrase.words());
    println!(
        "Write the phrase down. It is not stored and is not shown again. This server has seen \
         it. To keep a phrase off the server, make one with opendeploy-node root create and \
         install with --root-bundle"
    );
    Ok(bundle)
}

fn create(
    phrase_file: Option<PathBuf>,
    bundle: &Path,
    others: Vec<SigningKey>,
    threshold: Option<u64>,
) -> Result<()> {
    let phrase = Phrase::generate().context("generating the root phrase")?;
    let keys = RootKeys::of(&phrase);
    let file = match threshold {
        None => client::root::bundle(&keys),
        Some(threshold) => {
            let signers: Vec<_> = std::iter::once(keys.signing_key()).chain(others).collect();
            ensure!(
                (1..=signers.len() as u64).contains(&threshold),
                "the threshold is between 1 and the {} signers",
                signers.len()
            );
            let (custody, guard) = (keys.custody.wrapping_key(), keys.guard.wrapping_key());
            let mut file = bundle_of(signers, threshold, custody, guard);
            sign_bundle(&mut file, &keys.signing)?;
            file
        }
    };
    let saved = NewFile::create(bundle)?;
    match &phrase_file {
        Some(path) => save(path, format!("{}\n", *phrase.words()).as_bytes())?,
        None => println!("Root phrase: {}", *phrase.words()),
    }
    saved.write(bundle_line(&file).as_bytes())?;
    if let Some(path) = phrase_file {
        println!("Saved the phrase to {}", path.display());
    }
    println!("Bundle digest: {}", hex::encode(bundle_digest(&file)));
    match file.bundle.signers.len() {
        1 => println!(
            "Saved the bundle to {}. Install the cluster with --root-bundle",
            bundle.display()
        ),
        signers => println!(
            "Saved the bundle to {} with the signature of signer 1 of {signers}. Each other \
             signer adds its own with opendeploy-node root sign-bundle. Then install the \
             cluster with --root-bundle",
            bundle.display()
        ),
    }
    Ok(())
}

fn key(phrase_file: Option<PathBuf>, key_file: Option<PathBuf>, new: bool) -> Result<()> {
    let key = match (phrase_file, key_file) {
        (Some(path), _) => {
            if new {
                let phrase = Phrase::generate().context("generating the phrase")?;
                save(&path, format!("{}\n", *phrase.words()).as_bytes())?;
            }
            RootKeys::of(&phrase(&path)?).signing_key()
        }
        (None, Some(path)) => principal_key(seed(&path)?.as_ref()),
        (None, None) => unreachable!("clap requires a phrase file or a key file"),
    };
    println!("{}", hex::encode(key.public_key));
    Ok(())
}

fn sign_bundle_file(path: &Path, phrase_file: &Path) -> Result<()> {
    let mut file = bundle_file(path)?;
    let id = sign_bundle(&mut file, &RootKeys::of(&phrase(phrase_file)?).signing)?;
    rewrite(path, bundle_line(&file).as_bytes())?;
    println!("Bundle digest: {}", hex::encode(bundle_digest(&file)));
    println!(
        "Signed {} as signer {id}. It has {} of {} signatures",
        path.display(),
        file.signatures.len(),
        file.bundle.signers.len()
    );
    Ok(())
}

async fn connect(target: &Target) -> Result<Client> {
    let url = &target.url;
    let local = match url.host() {
        Some(url::Host::Ipv4(a)) => a.is_loopback(),
        Some(url::Host::Ipv6(a)) => a.is_loopback(),
        Some(url::Host::Domain("localhost")) => true,
        _ => false,
    };
    ensure!(
        url.scheme() == "wss" || (url.scheme() == "ws" && local),
        "use wss:// or a loopback ws:// tunnel"
    );
    let (client, driver) = websocket::connect(url.as_str()).await?;
    tokio::spawn(driver);
    Ok(client)
}

async fn open(connection: Connection, phrase: &Phrase) -> Result<Operator> {
    Ok(Operator {
        client: connect(&connection.target).await?,
        cluster: connection.target.trusted_genesis,
        checkpoint: connection.trusted_checkpoint,
        keys: RootKeys::of(phrase),
    })
}

impl Root {
    async fn connect(self) -> Result<Operator> {
        open(self.connection, &phrase(&self.phrase_file)?).await
    }
}

fn machine_keys(data: &Path) -> Result<auth::node::MachineKeys> {
    use auth::node::MachineKeys;
    MachineKeys::read(&data.join(MachineKeys::FILE)).context("reading node.keys")
}

impl Author {
    async fn connect(self) -> Result<Signer> {
        let connection = self.connection;
        let key = match (&self.phrase_file, &self.key_file) {
            (Some(path), _) => {
                let phrase = phrase(path)?;
                if self.control.is_none() {
                    return Ok(Signer::Root(open(connection, &phrase).await?));
                }
                RootKeys::of(&phrase).signing
            }
            (None, Some(path)) => seed(path)?,
            (None, None) => Arc::new(
                machine_keys(
                    self.node_data
                        .as_deref()
                        .context("missing node data directory")?,
                )?
                .signer(),
            ),
        };
        let position = match self.control {
            Some(file) => verify(
                &connection.target.trusted_genesis,
                connection.trusted_checkpoint.as_ref(),
                &control_file(&file)?,
            )?,
            None => {
                connect(&connection.target)
                    .await?
                    .control_from(
                        connection.target.trusted_genesis,
                        connection.trusted_checkpoint.clone(),
                    )
                    .await?
            }
        };
        Ok(Signer::Other {
            target: connection.target,
            key,
            position: Box::new(position),
        })
    }
}

fn confirm(yes: bool, terminal: bool, input: &mut impl BufRead) -> Result<()> {
    if yes {
        return Ok(());
    }
    ensure!(
        terminal,
        "nothing is signed: there is no terminal to ask on. Read what the file changes and pass \
         --yes to sign it"
    );
    print!("Sign this? [y/N] ");
    io::stdout().flush()?;
    let mut answer = String::new();
    input.read_line(&mut answer)?;
    let answer = answer.trim().to_ascii_lowercase();
    ensure!(answer == "y" || answer == "yes", "nothing is signed");
    Ok(())
}

async fn sign(author: Author, path: &Path, yes: bool) -> Result<()> {
    let signer = author.connect().await?;
    let mut file = signer_file(path)?;
    let (position, stated) = signer.reads(&file).await?;
    print!("{}", status::file(&position, &file, &stated)?);
    let terminal = io::stdin().is_terminal() && io::stdout().is_terminal();
    confirm(yes, terminal, &mut io::stdin().lock())?;
    let text = match &mut file {
        SignerFile::Decision(submission) => {
            sign_decision(&position, submission, signer.key())?;
            decision_file(submission)
        }
        SignerFile::Writes(writes) => {
            sign_writes(&position, writes, signer.key())?;
            write_file(writes)
        }
    };
    rewrite(path, text.as_bytes())?;
    println!("Signed {}", path.display());
    print!("{}", status::signatures(&position, &file)?);
    Ok(())
}

async fn submit(target: Target, path: &Path) -> Result<()> {
    let file = signer_file(path)?;
    let client = connect(&target).await?;
    let context = client.auth_methods().await?.admin;
    ensure!(
        context.is_some_and(|context| context.tenant == target.trusted_genesis),
        "cluster ID differs from the trusted one"
    );
    match file {
        SignerFile::Decision(submission) => {
            submit_decision(&client, submission).await?;
            println!("The leader accepted the decision");
        }
        SignerFile::Writes(writes) => {
            let total = writes.len();
            let pause = || tokio::time::sleep(Duration::from_secs(1));
            let sent = submit_writes(&client, writes, pause).await?;
            println!(
                "The leader accepted {} of {total} writes of the root",
                sent.accepted
            );
            if sent.repeated > 0 {
                println!(
                    "It took nothing from {}, whose copies it has already changed. \
                     opendeploy-node root status lists the copies",
                    sent.repeated
                );
            }
        }
    }
    Ok(())
}

pub(super) async fn run(action: Action) -> Result<()> {
    match action {
        Action::PrepareParticipant { data } => {
            worker::initialize_identity(&data).map_err(anyhow::Error::from_boxed)?;
            let keys = machine_keys(&data)?;
            let transport =
                application::pki::Secondary::of(&keys).context("invalid transport key")?;
            println!(
                "{}",
                serde_json::json!({
                    "key": hex::encode(keys.principal_key().public_key),
                    "fingerprint": hex::encode(transport.fingerprint),
                })
            );
            Ok(())
        }
        Action::Advertise {
            data,
            trusted_genesis,
            control,
            cluster_addr,
            public,
            member,
        } => {
            let position = verify(&trusted_genesis, None, &control_file(&control)?)?;
            let version = worker::advertise(
                &machine_keys(&data)?,
                position,
                cluster_addr,
                public,
                member,
            )
            .await
            .map_err(anyhow::Error::from_boxed)?;
            println!("Published route version {version}");
            Ok(())
        }
        Action::PrepareIdentity { data, out } => {
            let next = machine_keys(&data)?
                .with_fresh_identity()
                .context("generating participant keys")?;
            let transport =
                application::pki::Secondary::of(&next).context("invalid transport key")?;
            save(&out, &next.file().0)?;
            println!(
                "{}",
                serde_json::json!({
                    "key":hex::encode(next.principal_key().public_key),
                    "fingerprint":hex::encode(transport.fingerprint),
                })
            );
            Ok(())
        }
        Action::PrepareTransport { data, out } => {
            let keys = machine_keys(&data)?;
            let next = keys
                .with_fresh_transport()
                .context("generating transport key")?;
            let identity =
                application::pki::Secondary::of(&next).context("invalid transport key")?;
            save(&out, &next.file().0)?;
            println!("{}", hex::encode(identity.fingerprint));
            Ok(())
        }
        Action::Create {
            phrase_file,
            bundle,
            signers,
            threshold,
        } => create(phrase_file, &bundle, signers, threshold),
        Action::Key {
            phrase_file,
            key_file,
            new,
        } => key(phrase_file, key_file, new),
        Action::SignBundle { file, phrase_file } => sign_bundle_file(&file, &phrase_file),
        Action::Status {
            author,
            file,
            control_out,
        } => status::run(author, file, control_out).await,
        Action::CheckRecovery { root, held } => recovery::check(root, &held).await,
        Action::Propose(cmd) => propose::run(cmd).await,
        Action::Sign { author, file, yes } => sign(author, &file, yes).await,
        Action::Submit { target, file } => submit(target, &file).await,
        Action::RewrapRecovery(cmd) => recovery::rewrap(cmd).await,
        Action::RetireRecoveryCopies(cmd) => recovery::retire(cmd).await,
        Action::RestoreCustody(cmd) => recovery::restore(cmd).await,
        Action::ReplaceLeaderIdentity(args) => replace::run(args),
        Action::UnlockLeader(args) => replace::unlock(args),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use client::root::{Proposal, decision_status};
    use datamodel::{
        control::{
            AllSpaces, CustodyEntitlementSelectors as Selector, VerificationLevel,
            VerificationPolicy, WriteTrust,
        },
        entities::core::ControlWrite,
        protocols::ControlSubmission,
    };
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn a_created_root_is_private_durable_and_never_overwrites_an_existing_file() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let words = dir.path().join("phrase");
        let file = dir.path().join("bundle");
        create(Some(words.clone()), &file, vec![], None)?;
        assert_eq!(fs::metadata(&words)?.permissions().mode() & 0o777, 0o600);
        assert!(create(Some(words.clone()), &dir.path().join("other"), vec![], None).is_err());
        assert!(!dir.path().join("other").exists());
        let unused = dir.path().join("unused");
        assert!(create(Some(unused.clone()), &file, vec![], None).is_err());
        assert!(!unused.exists(), "a phrase that founds no cluster");
        assert_eq!(
            bundle(&file)?,
            RootKeys::of(&phrase(&words)?).bundle(),
            "the bundle file holds the public keys of the phrase"
        );
        let mut damaged = hex::decode(fs::read_to_string(&file)?.trim())?;
        let last = damaged.len() - 1;
        damaged[last] ^= 1;
        let other = dir.path().join("damaged");
        save(&other, hex::encode(damaged).as_bytes())?;
        assert!(bundle(&other).is_err());
        Ok(())
    }

    #[test]
    fn a_signature_is_given_on_an_answer_or_on_the_option_alone() {
        let answers = |yes, terminal, said: &str| confirm(yes, terminal, &mut said.as_bytes());
        for said in ["y\n", "Y\n", "yes\n", " yes \n"] {
            assert!(answers(false, true, said).is_ok(), "{said:?}");
        }
        for said in ["", "\n", "n\n", "no\n", "yesterday\n"] {
            assert!(answers(false, true, said).is_err(), "{said:?}");
        }
        let refused = answers(false, false, "y\n").unwrap_err().to_string();
        assert!(refused.contains("--yes"), "{refused}");
        assert!(answers(true, false, "").is_ok());
    }

    fn new_phrase(path: &Path) -> Result<RootKeys> {
        key(Some(path.into()), None, true)?;
        Ok(RootKeys::of(&phrase(path)?))
    }

    #[test]
    fn a_bundle_of_three_signers_is_refused_until_each_has_signed() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = |name: &str| dir.path().join(name);
        let second = new_phrase(&path("second"))?;
        let third = new_phrase(&path("third"))?;
        let others = vec![second.signing_key(), third.signing_key()];
        let file = path("bundle");
        assert!(
            create(
                Some(path("none")),
                &path("unreachable"),
                others.clone(),
                Some(4)
            )
            .is_err(),
            "three signers cannot reach a threshold of four"
        );
        create(Some(path("first")), &file, others, Some(2))?;
        let first = RootKeys::of(&phrase(&path("first"))?);
        assert!(bundle(&file).is_err(), "one signature of three");
        assert!(
            sign_bundle_file(&file, &path("first")).is_err(),
            "a signer signs once"
        );
        let stranger = new_phrase(&path("stranger"))?;
        assert!(sign_bundle_file(&file, &path("stranger")).is_err());
        sign_bundle_file(&file, &path("third"))?;
        assert!(bundle(&file).is_err(), "two signatures of three");
        sign_bundle_file(&file, &path("second"))?;
        let founded = bundle(&file)?;
        assert_eq!(founded.threshold, 2);
        let keys: Vec<_> = founded
            .signers
            .iter()
            .map(|s| &s.keys.signing_key)
            .collect();
        assert_eq!(
            keys,
            [
                &first.signing_key(),
                &second.signing_key(),
                &third.signing_key()
            ]
        );
        assert_eq!(founded.custody.wrapping_key, first.custody.wrapping_key());
        assert_eq!(founded.guard.wrapping_key, first.guard.wrapping_key());
        assert_ne!(
            founded.custody.wrapping_key,
            stranger.custody.wrapping_key()
        );
        assert_eq!(
            fs::metadata(&file)?.permissions().mode() & 0o777,
            0o600,
            "a signature keeps the file private"
        );
        Ok(())
    }

    /// A cluster with the root of these phrases, and its founding decision.
    pub(super) fn founded(
        keys: &RootKeys,
        threshold: u64,
        others: &[&RootKeys],
    ) -> (Verified, ControlWrite) {
        let signers = std::iter::once(keys)
            .chain(others.iter().copied())
            .map(RootKeys::signing_key)
            .collect();
        let (custody, guard) = (keys.custody.wrapping_key(), keys.guard.wrapping_key());
        let founding = control::Founding {
            bundle: bundle_of(signers, threshold, custody, guard).bundle,
            leader: datamodel::control::ParticipantKeys::member(
                public_key(&"11".repeat(32)).unwrap(),
                [1; 32],
            ),
            standbys: vec![],
            leader_entitlement: Some(vec![Selector::AllSpaces(AllSpaces {})]),
            verification: VerificationPolicy {
                write_trust: WriteTrust::VerifiedWrites,
                leader_projections: true,
                worker_minimum: VerificationLevel::Projection,
            },
            nonce: [9; 32],
        };
        let write = ControlWrite {
            changes: founding.changes(),
            signatures: vec![],
        };
        (control::genesis(&write.changes, &[]).unwrap(), write)
    }

    fn reported(position: &Verified, submission: &ControlSubmission) -> Result<String> {
        let file = SignerFile::Decision(submission.clone());
        status::file(position, &file, &Stated::default())
    }

    #[test]
    fn a_decision_file_round_trips_and_names_its_kind() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let first = RootKeys::of(&Phrase::generate().unwrap());
        let second = RootKeys::of(&Phrase::generate().unwrap());
        let (position, founding) = founded(&first, 2, &[&second]);
        let mut proposal = Proposal::new(&position);
        proposal.verification.write_trust = WriteTrust::TrustedLeader;
        let mut submission = proposal.finish()?;
        sign_decision(&position, &mut submission, &first.signing)?;

        let path = dir.path().join("decision");
        save(&path, decision_file(&submission).as_bytes())?;
        let text = fs::read_to_string(&path)?;
        assert!(text.starts_with("decision ") && text.ends_with('\n'));
        assert_eq!(text.lines().count(), 1);
        let SignerFile::Decision(mut read) = signer_file(&path)? else {
            panic!("a decision file reads as a decision");
        };
        assert_eq!(read, submission);
        let report = reported(&position, &read)?;
        assert!(
            report.contains("- Write trust: verified-writes"),
            "{report}"
        );
        assert!(report.contains("+ Write trust: trusted-leader"), "{report}");
        assert!(
            report.contains("Signed by: signer 1 of the root"),
            "{report}"
        );
        assert!(
            report.contains("Takes 1 more signature of the root, of signers 2"),
            "{report}"
        );

        sign_decision(&position, &mut read, &second.signing)?;
        rewrite(&path, decision_file(&read).as_bytes())?;
        assert_eq!(fs::metadata(&path)?.permissions().mode() & 0o777, 0o600);
        let SignerFile::Decision(signed) = signer_file(&path)? else {
            panic!("a signed decision file reads as a decision");
        };
        assert!(decision_status(&position, &signed)?.authorised);
        assert!(reported(&position, &signed)?.contains("authorise the decision"));

        let exported = ControlSequence {
            checkpoint: None,
            first: EntityVersion(1),
            writes: vec![founding],
        };
        let other = dir.path().join("control");
        save(&other, control_line(&exported).as_bytes())?;
        assert_eq!(control_file(&other)?, exported);
        assert_eq!(verify(&position.cluster_id, None, &exported)?, position);
        assert!(
            signer_file(&other).is_err(),
            "a control sequence is no signer file"
        );
        assert!(control_file(&path).is_err());
        assert!(bundle_file(&path).is_err());
        Ok(())
    }

    #[tokio::test]
    async fn a_signer_that_a_decision_adds_signs_it_on_a_saved_control_sequence() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = |name: &str| dir.path().join(name);
        let first = RootKeys::of(&Phrase::generate().unwrap());
        let (position, founding) = founded(&first, 1, &[]);
        let added = new_phrase(&path("added"))?;
        let mut proposal = Proposal::new(&position);
        let id = proposal.create_principal(added.signing_key());
        proposal.root.signers.push(id);
        proposal.root.threshold = 2;
        let mut submission = proposal.finish()?;
        sign_decision(&position, &mut submission, &first.signing)?;
        assert!(!decision_status(&position, &submission)?.authorised);
        save(&path("decision"), decision_file(&submission).as_bytes())?;
        let exported = ControlSequence {
            checkpoint: None,
            first: EntityVersion(1),
            writes: vec![founding],
        };
        save(&path("control"), control_line(&exported).as_bytes())?;

        // No leader answers at this address: the position comes from the file.
        let author = Author {
            connection: Connection {
                target: Target {
                    url: "ws://127.0.0.1:9/tunnel".parse().unwrap(),
                    trusted_genesis: position.cluster_id,
                },
                trusted_checkpoint: None,
            },
            phrase_file: Some(path("added")),
            key_file: None,
            node_data: None,
            control: Some(path("control")),
        };
        sign(author, &path("decision"), true).await?;
        let SignerFile::Decision(signed) = signer_file(&path("decision"))? else {
            panic!("a signed decision file reads as a decision");
        };
        assert!(decision_status(&position, &signed)?.authorised);
        Ok(())
    }
}
