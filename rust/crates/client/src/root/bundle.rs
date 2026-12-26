//! The installation bundle of a cluster: the signers of its root, their
//! threshold and its two recovery recipients. Each signer contributes its
//! signing key and signs the finished file.
use super::*;
use datamodel::{control::WrappingKey, entities::core::RootBundleFile};

/// The signed bundle of a cluster whose root is one phrase.
pub fn bundle(keys: &RootKeys) -> RootBundleFile {
    keys.bundle_file()
}

/// The bundle of several signers, in the order of their IDs from 1, with
/// no signature yet. The recipients take the keys of whoever holds
/// recovery, as `RootKeys` derives them.
pub fn bundle_of(
    signers: Vec<SigningKey>,
    threshold: u64,
    custody: WrappingKey,
    guard: WrappingKey,
) -> RootBundleFile {
    RootBundleFile {
        bundle: vault::root_bundle(signers, threshold, custody, guard),
        signatures: vec![],
    }
}

/// What each signer signs, and what an installer is given to compare.
pub fn bundle_digest(file: &RootBundleFile) -> [u8; 32] {
    control::root_bundle_digest(&file.bundle)
}

/// Adds the signature of the signer that holds this key. Returns its ID.
pub fn sign_bundle(file: &mut RootBundleFile, key: &Arc<Ed25519KeyPair>) -> Result<u32> {
    let signer = RootSigner::of(&file.bundle.signers, key.clone())
        .context("this key is no signer of the bundle")?;
    signer
        .sign_bundle(file)
        .with_context(|| format!("signer {} has signed the bundle already", signer.id))?;
    Ok(signer.id)
}

/// Checks a finished bundle file: its laws and one signature of every
/// signer.
pub fn verify_bundle(file: &RootBundleFile) -> Result<()> {
    vault::verify_bundle_file(file)
        .map_err(|law| anyhow::anyhow!("{} ({})", law.name, law.written))?;
    Ok(())
}
