//! The root gives a principal with an entitlement the keys that no holder
//! is left to give. The recovered keys stay on the operator's device, each
//! answer is encrypted for the principal that asked.
use super::*;
use custody::Share;
use datamodel::protocols::{
    CustodyAnswer, CustodyRestoreRequest, KeyRequestMaterial, TransferRequest,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    time::{Duration, Instant},
};

const POLL: Duration = Duration::from_secs(1);
/// A custodian on a worker asks for its keys one after the other.
const NEXT: Duration = Duration::from_millis(100);
const PATIENCE: Duration = Duration::from_secs(90);

/// The request is the one that the principal signed on this control head
/// for a key that its entitlement covers.
fn asked(position: &Verified, principal: u32, wait: &TransferRequest) -> bool {
    let state = &position.state;
    let request = &wait.request;
    let key = &wait.custody;
    let KeyRequestMaterial::ScopeShare(wanted) = &request.material else {
        return false;
    };
    let entitlement = control::entitlement(state, principal);
    let signer = control::principal(state, principal);
    entitlement
        .zip(signer)
        .is_some_and(|(entitlement, signer)| {
            request.principal_id == principal
                && request.control_head == position.control_head
                && request.standby_assignment_id.is_none()
                && wanted.entitlement_id == entitlement.value.id
                && wanted.key_id == key.key.id
                && control::covers(&entitlement.value.selectors, &key.key.scope.kind)
                && vault::verify_control_key(
                    &signer.keys.signing_key,
                    &request.digest(&key.cluster),
                    &request.signature,
                )
        })
}

impl Operator {
    /// The whole keys of the custodial keys from copies that the custody
    /// key of the operator opens, where there are any. Every read counts
    /// against the rate of this address, so one asks for all of them.
    async fn recovered(
        &self,
        inventory: &Inventory,
        wanted: &BTreeSet<u64>,
    ) -> Result<BTreeMap<u64, Share>> {
        let mut shares = BTreeMap::new();
        let references = recovery::by_reference(&inventory.coverage, |_| true);
        for (recipient, material) in references {
            let mut keys = material.keys;
            keys.retain(|id| wanted.contains(id) && !shares.contains_key(id));
            if keys.is_empty() {
                continue;
            }
            let from = self.held(&inventory.position.state, Purpose::Custody, &recipient);
            let copies = self
                .recovery_copies(inventory, recipient, keys, vec![])
                .await?;
            for copy in &copies.keys {
                let key = recovery::context(inventory, copy);
                let share = match self.keys.custody.open_key_copy(&from, &key, copy) {
                    Some((custodian, Some(leader))) => custodian.combine(&leader),
                    Some((private, None)) => Some(private),
                    None => None,
                };
                if let Some(share) = share {
                    shares.insert(copy.unredacted.key_id, share);
                }
            }
        }
        Ok(shares)
    }

    /// Return the number of keys the principal lacked, once it holds them
    /// all.
    pub async fn restore_custody(&self, principal: u32) -> Result<usize> {
        let inventory = self.inventory().await?;
        let position = &inventory.position;
        let signer = self.signer(position)?;
        ensure!(
            control::entitlement(&position.state, principal).is_some(),
            "principal {principal} holds no custody entitlement"
        );
        let mut shares: BTreeMap<u64, Share> = BTreeMap::new();
        let mut transfers = vec![];
        let mut lacking = None;
        let mut left = usize::MAX;
        let mut progress = Instant::now();
        loop {
            let mut request = CustodyRestoreRequest {
                control_head: position.control_head,
                principal_id: principal,
                transfers: std::mem::take(&mut transfers),
                nonce: [0; 32],
                signer_id: signer.id,
                signature: [0; 64],
            };
            getrandom::fill(&mut request.nonce)
                .map_err(|_| anyhow::anyhow!("randomness unavailable"))?;
            request.signature = signer.sign(&request.digest(&self.cluster));
            let mut pause = if request.transfers.is_empty() {
                POLL
            } else {
                NEXT
            };
            let status = patiently(|| async {
                let status = self.client.restore_custody(request.clone()).await?;
                Ok(status)
            })
            .await?;
            let total = *lacking.get_or_insert(status.missing.len());
            if status.missing.is_empty() {
                return Ok(total);
            }
            if status.missing.len() < left {
                left = status.missing.len();
                progress = Instant::now();
            }
            if !status.waiting.is_empty() {
                pause = Duration::ZERO;
            }
            for wait in &status.waiting {
                let key = &wait.custody;
                // The join ID covers inputs only the custodian knows.
                ensure!(
                    key.cluster == self.cluster
                        && key.suite == inventory.suite
                        && inventory.keys.contains(&key.key)
                        && asked(position, principal, wait),
                    "the leader asks for a key that principal {principal} did not request or \
                     may not hold"
                );
            }
            let waiting = status.waiting.iter().map(|wait| wait.custody.key.id);
            let mut unread: BTreeSet<u64> = waiting.collect();
            unread.retain(|id| !shares.contains_key(id));
            if !unread.is_empty() {
                unread.extend(status.missing.iter().filter(|id| !shares.contains_key(id)));
                shares.extend(self.recovered(&inventory, &unread).await?);
            }
            for wait in status.waiting {
                let id = wait.custody.key.id;
                let share = shares.get(&id).with_context(|| {
                    format!(
                        "the custody recovery key of this device opens no recovery copy of key \
                         {id}"
                    )
                })?;
                transfers.push(CustodyAnswer {
                    join_id: wait.join_id,
                    transfer: share.transfer(&wait).context("invalid custody recipient")?,
                });
            }
            ensure!(
                progress.elapsed() < PATIENCE,
                "principal {principal} does not take its keys, {left} are missing. Check that \
                 its node is connected, then run the command again"
            );
            tokio::time::sleep(pause).await;
        }
    }
}
