//! Only the requested master key or primary share crosses the machine
//! boundary. A standby owns its signing key before it receives any SMK.
use super::*;
use datamodel::protocols::{
    MasterVersion, PrimaryMaterialRequest, PrimaryMaterialRequestMaterial as Item,
    PrimaryMaterialTransfer,
};

#[derive(Debug)]
pub struct ReplicaMachine {
    machine: Credential,
    identity: Credential,
}

impl ReplicaMachine {
    pub fn from_machine(machine: Credential) -> Self {
        let identity = Credential(derive(&machine.0, b"replica identity").to_vec());
        Self { machine, identity }
    }
    pub fn public_key(&self) -> NonEmptyBytes {
        node_public_key(&self.identity)
    }
    pub fn sign(&self, digest: &[u8; 32]) -> NonEmptyBytes {
        NonEmptyBytes(node_signer(&self.identity).sign(digest).as_ref().to_vec())
    }
    pub fn slot(
        &self,
        tenant: [u8; 32],
        node: u64,
        version: &MasterVersion,
        recipient: &custody::Recipient,
        t: &PrimaryMaterialTransfer,
    ) -> Option<SecretKeyslot> {
        let key = recipient.open_primary(t)?;
        if key.len() != 32 {
            return None;
        }
        recovery::slot(
            tenant,
            false,
            node,
            &self.machine.0,
            version,
            &key,
            &self.identity,
        )
    }
    pub fn unlock(
        &self,
        tenant: [u8; 32],
        node: u64,
        suite: CustodySuite,
        slots: &[SecretKeyslot],
    ) -> Option<Master> {
        let master = Master::from_machine(tenant, suite, node, &self.machine, slots)?;
        (master.signing_public_key() == self.public_key()).then_some(master)
    }
}

impl Master {
    /// Keep an existing leader's identity when it becomes a standby.
    pub fn replica_machine(&self) -> ReplicaMachine {
        ReplicaMachine {
            machine: self.local_file(),
            identity: Credential(self.identity.0.clone()),
        }
    }
    pub fn transfer(
        &self,
        request: &PrimaryMaterialRequest,
        digest: &[u8; 32],
        pair: Option<&CustodianPair>,
    ) -> Option<PrimaryMaterialTransfer> {
        let encrypt = |bytes: &[u8]| custody::encrypt_primary(&request.recipient, digest, bytes);
        let mut t = match &request.material {
            Item::MasterVersion(v) if v.key_version == self.version => match v.purpose {
                KeyPurpose::Keeper => encrypt(&self.keeper.0)?,
                KeyPurpose::PrimaryMaster => encrypt(&self.key.0)?,
            },
            Item::CustodianPairId(id) if self.suite == CustodySuite::Tdh2a && pair?.id == *id => {
                encrypt(&self.share(pair?.primary_point)?.material())?
            }
            _ => return None,
        };
        t.signature = Some(NonEmptyBytes(
            self.signer().sign(&t.digest()).as_ref().to_vec(),
        ));
        Some(t)
    }
}
