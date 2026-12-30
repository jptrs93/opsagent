//! Verify each proof against the public origin immediately before that
//! write, including when the origin changes within a single block.
use super::*;

impl AuthorityPolicy {
    pub(super) fn set_public_origin(&mut self, origin: Option<&str>) -> Result<()> {
        self.rp_id = origin
            .map(crate::public_origin)
            .transpose()?
            .unwrap_or_default()
            .to_owned();
        self.origin = origin.unwrap_or_default().to_owned();
        Ok(())
    }
}

impl CoreVerifier {
    pub(super) fn public_origin(&self) -> Option<&str> {
        let row = self.rows.get(&(SYSTEM_CONFIG, 1))?;
        SystemConfig::visible(row.value.as_ref()?)
            .settings()
            .auth()
            .public_origin()
    }

    /// The leader can only revoke the complete ordered set of live passkeys
    /// immediately after a change of origin. No event is needed for an empty set.
    pub(super) fn check_passkey_revocations(&self, next: Option<&CoreEvent>) -> Result<bool> {
        let event = next.filter(|e| e.header.operation_id == system::REVOKE_PASSKEYS);
        let mut mutations = event.into_iter().flat_map(|e| &e.mutations);
        for k in self.all::<UserKey>() {
            if k.status() == UserKeyStatus::Revoked
                || !matches!(k.material(), UserKeyMaterialView::WebAuthnKey(_))
            {
                continue;
            }
            let mutation = mutations.next().ok_or(Error::Denied)?;
            let expected = revoked(&k)?;
            proof::require(
                mutation.header.entity_id == k.id()
                    && mutation.unredacted.as_deref() == Some(expected.as_bytes()),
            )?;
        }
        proof::require(mutations.next().is_none())?;
        Ok(event.is_some())
    }
}
