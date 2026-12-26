//! The root signs the pin of a new cluster CA that the leader offers.
use super::*;
use crate::{Exchange, msg::RotateClusterCa as Ca};
use datamodel::protocols::{ClusterCaRequest, ControlSubmission};

/// The offer of a new cluster CA within its exchange. The signers add
/// their signatures to `submission` as to any decision. `commit` sends it
/// in this exchange. A decision that was signed after the exchange ended
/// goes with `Operator::submit_cluster_ca`.
#[derive(Debug)]
pub struct CaRotation {
    exchange: Exchange<Ca>,
    /// The fingerprint that the leader offers, checked under its key.
    pub fingerprint: [u8; 32],
    /// The decision that makes it the cluster CA, with no signature yet.
    pub submission: ControlSubmission,
}

impl CaRotation {
    pub async fn commit(mut self) -> Result<()> {
        self.exchange.send(Ca::Request(Box::new(self.submission)))?;
        match self.exchange.next().await? {
            Ca::Result(_) => Ok(()),
            Ca::Refused(e) => Err(Error::from(e).into()),
            _ => bail!("expected a cluster CA receipt"),
        }
    }
}

impl Operator {
    /// Asks the leader for a new cluster CA on the control head of the
    /// inventory and prepares the decision for its fingerprint.
    pub async fn begin_cluster_ca(&self, inventory: &Inventory) -> Result<CaRotation> {
        let position = &inventory.position;
        let state = &position.state;
        let signer = self.signer(position)?;
        let mut request = ClusterCaRequest {
            control_head: position.control_head,
            nonce: [0; 32],
            signer_id: signer.id,
            signature: [0; 64],
        };
        getrandom::fill(&mut request.nonce)
            .map_err(|_| anyhow::anyhow!("randomness unavailable"))?;
        let digest = request.digest(&self.cluster);
        request.signature = signer.sign(&digest);
        let (exchange, offer) = patiently(|| async {
            let mut exchange = self.client.rotate_cluster_ca(request.clone())?;
            match exchange.next().await? {
                Ca::Offer(v) => Ok((exchange, v)),
                Ca::Refused(e) => Err(Error::from(e).into()),
                _ => bail!("expected a cluster CA offer"),
            }
        })
        .await?;
        ensure!(
            vault::valid_ca_offer(&offer, &digest, control::leader(state)),
            "invalid leader signature on the cluster CA offer"
        );
        let mut proposal = Proposal::new(position);
        proposal.ca_fingerprint = offer.fingerprint;
        Ok(CaRotation {
            exchange,
            fingerprint: offer.fingerprint,
            submission: proposal.finish()?,
        })
    }

    /// Sends the decision of an earlier `begin_cluster_ca` with the
    /// signatures collected since, in an exchange of its own. The leader
    /// offers the same CA again while the control head stays. Returns the
    /// new fingerprint.
    pub async fn submit_cluster_ca(
        &self,
        inventory: &Inventory,
        submission: ControlSubmission,
    ) -> Result<[u8; 32]> {
        let decided = decision::authorised(&inventory.position, &submission)?;
        let decided = decided.candidate.state.cluster_identity.value;
        let mut rotation = self.begin_cluster_ca(inventory).await?;
        ensure!(
            rotation.fingerprint == decided.cluster_ca_fingerprint,
            "the leader offers another cluster CA than the one that the file decides. Begin \
             the rotation again"
        );
        rotation.submission = submission;
        rotation.commit().await?;
        Ok(decided.cluster_ca_fingerprint)
    }

    /// Replaces the internal cluster CA in one call, for a root whose
    /// threshold is one. Returns the new fingerprint.
    pub async fn rotate_cluster_ca(&self) -> Result<[u8; 32]> {
        on_current_head(async || {
            let inventory = self.inventory().await?;
            let position = &inventory.position;
            let mut rotation = self.begin_cluster_ca(&inventory).await?;
            sign_decision(position, &mut rotation.submission, &self.keys.signing)?;
            decision::authorised(position, &rotation.submission)?;
            let fingerprint = rotation.fingerprint;
            rotation.commit().await?;
            Ok(fingerprint)
        })
        .await
    }
}
