//! Only the requested guard version, leader share or key of the leader
//! scope crosses the machine boundary. A standby owns its signing key
//! before it receives any of them.
use super::*;
use datamodel::protocols::{KeyRequest, KeyRequestMaterial as Item, KeyTransfer};

/// The record that a request of a standby asks the material of.
#[derive(Debug)]
pub enum Supplied<'a> {
    Guard(&'a GuardKey),
    Leader(&'a CustodianPair),
    /// The public key or the custodian point that the leader and the
    /// standbys hold of a key of the leader scope.
    LeaderScope(u64, [u8; 32]),
}

impl NodeKeys {
    /// The holder of the material answers one request, names its principal
    /// and signs. The caller has checked the request.
    pub fn transfer(
        &self,
        request: &KeyRequest,
        digest: &[u8; 32],
        sender: u32,
        supplied: Supplied<'_>,
    ) -> Option<KeyTransfer> {
        let seal = |bytes: &[u8]| custody::seal_transfer(&request.recipient, digest, bytes);
        let mut t = match (&request.material, supplied) {
            (Item::GuardKeyId(id), Supplied::Guard(guard)) if guard.id == *id => {
                seal(&self.guard(guard.version)?.material.0)?
            }
            (Item::CustodianPairId(id), Supplied::Leader(pair))
                if self.suite == CustodySuite::Tdh2a && pair.id == *id =>
            {
                seal(&self.share(pair.leader_point)?.material())?
            }
            (Item::LeaderScopeKey(wanted), Supplied::LeaderScope(key, point))
                if wanted.key_id == key =>
            {
                seal(&self.share(point)?.material())?
            }
            _ => return None,
        };
        t.sender = Some(sender);
        t.signature = Some(
            self.machine_keys
                .signer()
                .sign(&t.digest())
                .as_ref()
                .try_into()
                .ok()?,
        );
        Some(t)
    }
}
