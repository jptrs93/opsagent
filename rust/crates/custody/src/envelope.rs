//! The envelope of every transfer of a scope key or a guard key. The
//! receiver makes a one-time X-Wing key pair for each request. The sender
//! seals the material to it and binds it to the digest of the request.
//! The caller checks the signature of the request and signs the transfer.
use super::{Hash, Hkdf, KeyTransfer, NonEmptyBytes, Sha256, Zeroizing, open, seal};
use x_wing::{
    DecapsulationKeyRejectNonContrib, Decapsulator, Encapsulate, EncapsulationKey, Generate,
    KeyExport, SharedKey, TryDecapsulate,
};

#[derive(Debug)]
pub struct Receiver {
    private: Box<DecapsulationKeyRejectNonContrib>,
    pub destination: NonEmptyBytes,
}

fn transfer_key(shared: SharedKey, digest: &Hash) -> Zeroizing<Hash> {
    let shared = Zeroizing::new(shared);
    let mut key = Zeroizing::new([0; 32]);
    Hkdf::<Sha256>::new(
        Some(b"OpenDeploy/key-transfer/x-wing/v1"),
        shared.as_slice(),
    )
    .expand(digest, &mut *key)
    .unwrap();
    key
}

impl Receiver {
    pub fn new() -> Option<Self> {
        let private = Box::new(DecapsulationKeyRejectNonContrib::try_generate().ok()?);
        let destination = NonEmptyBytes(private.encapsulation_key().to_bytes().to_vec());
        Some(Self {
            private,
            destination,
        })
    }

    /// Compare the request hash of the transfer with the request first.
    pub fn open(&self, transfer: &KeyTransfer) -> Option<Zeroizing<Vec<u8>>> {
        let encapsulation = transfer.encapsulation.0.as_slice().try_into().ok()?;
        let shared = self.private.try_decapsulate(encapsulation).ok()?;
        let key = transfer_key(shared, &transfer.request_hash);
        open(&key, &transfer.request_hash, &transfer.ciphertext.0)
    }
}

/// The transfer of a sender that has not named itself or signed yet.
pub fn seal_transfer(
    recipient: &NonEmptyBytes,
    digest: &Hash,
    bytes: &[u8],
) -> Option<KeyTransfer> {
    let public = EncapsulationKey::try_from(recipient.0.as_slice()).ok()?;
    let (encapsulation, shared) = public.encapsulate();
    let key = transfer_key(shared, digest);
    Some(KeyTransfer {
        request_hash: *digest,
        sender: None,
        encapsulation: NonEmptyBytes(encapsulation.to_vec()),
        ciphertext: NonEmptyBytes(seal(&key, digest, bytes)?),
        signature: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use datamodel::{
        Record,
        protocols::{KeyRequest, KeyRequestMaterial},
    };

    #[test]
    fn only_the_named_recipient_can_open_the_exact_transfer() {
        let receiver = Receiver::new().unwrap();
        let digest = [0x15; 32];
        let material = [0x30; 64];
        let t = seal_transfer(&receiver.destination, &digest, &material).unwrap();
        assert_eq!(receiver.destination.0.len(), x_wing::ENCAPSULATION_KEY_SIZE);
        assert_eq!(t.encapsulation.0.len(), x_wing::CIPHERTEXT_SIZE);
        let t = KeyTransfer::decode(&t.encoded()).unwrap();
        assert_eq!(receiver.open(&t).unwrap().as_slice(), material);
        assert!(Receiver::new().unwrap().open(&t).is_none());
        for change in [
            |t: &mut KeyTransfer| t.request_hash[0] ^= 1,
            |t: &mut KeyTransfer| t.encapsulation.0[0] ^= 1,
            |t: &mut KeyTransfer| t.encapsulation.0.truncate(32),
            |t: &mut KeyTransfer| t.ciphertext.0[0] ^= 1,
        ] {
            let mut changed = t.clone();
            change(&mut changed);
            assert_ne!(t.digest(), changed.digest());
            assert!(receiver.open(&changed).is_none());
        }
        let mut named = t.clone();
        named.sender = Some(4);
        assert_ne!(t.digest(), named.digest());
        named.signature = Some([7; 64]);
        assert_eq!(named.digest(), {
            named.signature = None;
            named.digest()
        });
    }

    #[test]
    fn the_signature_of_a_request_covers_the_cluster_the_principal_and_the_whole_recipient() {
        let mut request = KeyRequest {
            control_head: [5; 32],
            principal_id: 7,
            material: KeyRequestMaterial::CustodianPairId(7),
            standby_assignment_id: Some(2),
            recipient: Receiver::new().unwrap().destination,
            signature: [0; 64],
        };
        let digest = request.digest(&[2; 32]);
        request.signature = [7; 64];
        assert_eq!(digest, request.digest(&[2; 32]));
        assert_ne!(digest, request.digest(&[3; 32]));
        for change in [
            |r: &mut KeyRequest| r.principal_id = 8,
            |r: &mut KeyRequest| r.control_head[0] ^= 1,
            |r: &mut KeyRequest| r.material = KeyRequestMaterial::GuardKeyId(7),
            |r: &mut KeyRequest| r.standby_assignment_id = Some(3),
            |r: &mut KeyRequest| r.recipient.0.truncate(32),
        ] {
            let mut changed = request.clone();
            change(&mut changed);
            assert_ne!(digest, changed.digest(&[2; 32]));
        }
        request.recipient.0.truncate(32);
        assert!(seal_transfer(&request.recipient, &digest, &[0; 32]).is_none());
    }
}
