//! Only the read bearer persists across browser restarts. A reconnect
//! in the same tab can reuse a temporary signing key after checking its
//! committed binding. Permanent keys are requested for individual actions.
use super::*;
mod admin;
mod agents;
mod credentials;
mod keys;
mod links;
pub(super) use credentials::account_view;
use credentials::{PermanentKey, enroll};
use datamodel::{
    Record,
    authority::{
        MAX_USER_KEY_LIFETIME, ProofScheme, WebAuthnAssertion, WriteProof, passkey_challenge,
    },
    entities::core::{
        NonEmptyBytes, UserKeyMaterial, UserKeyStatus, UserSigningKey, UserSigningKeyStatus,
    },
    operation_id::client as op,
};
use ring::{
    rand::{SecureRandom, SystemRandom},
    signature::{Ed25519KeyPair, KeyPair},
};

enum Signer {
    UserKey,
    TemporaryKey,
}

struct Key {
    tenant: [u8; 32],
    pair: Arc<Ed25519KeyPair>,
    binding: Option<(UserSigningKey, i64)>,
}

thread_local! {
    static LOCAL: RefCell<Option<Key>>=const {RefCell::new(None)};
}

pub fn clear() {
    LOCAL.with(|v| v.take());
}

// A session holds neither the control state nor the custodian pair that
// name the author of a contribution, so the browser takes a release from
// the leader as it takes its view.
pub(super) fn relayed(_: &p::CustodyKeyContext, _: &p::ReleaseContribution, _: &[u8; 32]) -> bool {
    true
}

fn proof(key_id: u64) -> WriteProof {
    WriteProof {
        key_id,
        scheme: ProofScheme::Ed25519,
        signature: vec![],
    }
}

pub(super) fn current(ctx: &p::SigningContext, session: &p::SessionInfo) -> Option<UserSigningKey> {
    LOCAL.with_borrow_mut(|v| {
        let k = v.as_mut()?;
        k.binding = ctx
            .signing_keys
            .iter()
            .zip(&ctx.signing_key_times)
            .find_map(|(s, &accepted)| {
                let expires = accepted.saturating_add(s.lifetime);
                (session.kind == p::SessionKind::User
                    && s.status == UserSigningKeyStatus::Active
                    && (accepted..expires).contains(&ctx.issued_at)
                    && s.user_id == session.principal_id
                    && s.public_key == k.pair.public_key().as_ref()
                    && k.tenant == ctx.tenant
                    && ctx
                        .credentials
                        .iter()
                        .any(|c| c.id == s.user_key_id && c.status == UserKeyStatus::Active))
                .then(|| (s.clone(), expires))
            });
        k.binding.as_ref().map(|(key, _)| key.clone())
    })
}

fn admission(
    ctx: &p::SigningContext,
    event: &datamodel::wire::CoreEvent,
) -> Result<Option<[u8; 32]>> {
    if event.header.operation_id != op::USER_APPROVAL {
        return Ok(None);
    }
    let user = event
        .mutations
        .first()
        .ok_or_else(|| bad("Missing user"))?
        .header
        .entity_id;
    let mut keys = ctx
        .pending_keys
        .iter()
        .filter(|k| k.user_id == user && k.status == UserKeyStatus::Active)
        .peekable();
    if keys.peek().is_none() {
        return Err(bad("No pending credential to approve"));
    }
    Ok(Some(datamodel::authority::admission(keys)))
}

fn sign(
    w: &mut p::ProposedWrite,
    parts: Option<&p::CustodialWriteParts>,
    ctx: &p::SigningContext,
    s: &p::SessionInfo,
) -> Result<()> {
    let k = current(ctx, s).ok_or_else(|| bad("No live signing key in this tab"))?;
    let mut p = proof(k.id);
    let event = w
        .signing_event(parts)
        .map_err(|_| bad("Invalid proposal"))?;
    let admitted = admission(ctx, &event)?;
    let digest = p
        .challenge(&ctx.tenant, &event, admitted)
        .map_err(|_| bad("Cannot sign this proposal"))?;
    p.signature =
        LOCAL.with_borrow(|key| key.as_ref().unwrap().pair.sign(&digest).as_ref().to_vec());
    w.signature = Some(NonEmptyBytes(p.encoded()));
    Ok(())
}

impl Browser {
    fn identity(&self) -> Result<p::SessionInfo> {
        self.session
            .borrow()
            .clone()
            .ok_or_else(|| bad("Please sign in"))
    }

    async fn endorse(
        ctx: &p::SigningContext,
        assertion: &Function,
        write: &mut p::ProposedWrite,
    ) -> Result<()> {
        PermanentKey::select(ctx, assertion, write.header.operation_id)
            .await?
            .sign(ctx, assertion, write)
            .await
    }

    async fn activate(
        &self,
        session: &p::SessionInfo,
        ctx: &p::SigningContext,
        assertion: &Function,
    ) -> Result<()> {
        let parent = PermanentKey::select(ctx, assertion, op::ENABLE_WRITES).await?;
        let rng = SystemRandom::new();
        let seed = Ed25519KeyPair::generate_pkcs8(&rng)
            .map_err(|_| bad("Cannot generate a signing key"))?;
        let pair = Ed25519KeyPair::from_pkcs8(seed.as_ref())
            .map_err(|_| bad("Cannot open signing key"))?;
        let key = UserSigningKey {
            id: 0,
            user_id: session.principal_id,
            user_key_id: parent.id,
            lifetime: MAX_USER_KEY_LIFETIME,
            public_key: pair.public_key().as_ref().try_into().unwrap(),
            status: UserSigningKeyStatus::Active,
        };
        let mut w = session.write(
            op::ENABLE_WRITES,
            ctx.issued_at,
            [Mutation::Create(key.into())],
        );
        parent.sign(ctx, assertion, &mut w).await?;
        self.client.enable_writes(w).await.map_err(failure)?;
        LOCAL.with(|v| {
            v.replace(Some(Key {
                tenant: ctx.tenant,
                pair: Arc::new(pair),
                binding: None,
            }))
        });
        Ok(())
    }

    async fn context(
        &self,
        session: &p::SessionInfo,
        assertion: &Function,
    ) -> Result<p::SigningContext> {
        self.write_context(session, assertion, None)
            .await?
            .map(|(context, _)| context)
            .ok_or_else(|| bad("Missing signing context"))
    }

    /// The first reveal in a bearer-only tab may need a signing prompt.
    /// Once bound, the ephemeral key signs locally without a preliminary
    /// exchange. The leader and custodians check revocation independently.
    pub(super) async fn release_signer(
        &self,
        assertion: &Function,
    ) -> Result<client::ReleaseSigner> {
        let session = self.identity()?;
        let cached = || {
            LOCAL.with_borrow(|v| {
                let key = v.as_ref()?;
                let (binding, expires) = key.binding.as_ref()?;
                (session.kind == p::SessionKind::User
                    && key.tenant == session.cluster
                    && binding.user_id == session.principal_id
                    && *expires > Date::now() as i64)
                    .then(|| client::ReleaseSigner {
                        cluster: key.tenant,
                        id: binding.id,
                        key: key.pair.clone(),
                    })
            })
        };
        if let Some(signer) = cached() {
            return Ok(signer);
        }
        let ctx = self.context(&session, assertion).await?;
        current(&ctx, &session).ok_or_else(|| bad("No live signing key in this tab"))?;
        cached().ok_or_else(|| bad("Signing key does not match this user"))
    }

    async fn write_context(
        &self,
        session: &p::SessionInfo,
        assertion: &Function,
        proposal: Option<&p::ProposedWrite>,
    ) -> Result<Option<(p::SigningContext, Signer)>> {
        if proposal.is_some_and(|w| {
            w.mutations
                .iter()
                .all(|m| EntityType::is_reported(m.header.entity_type))
        }) {
            return Ok(None);
        }
        let get = || async {
            self.inventory(session)
                .await?
                .ok_or_else(|| bad("Missing signing context"))
        };
        let mut ctx = get().await?;
        // A permanent proof needs only the account challenge. Avoid enabling
        // a temporary key (and a second signing prompt) just to sign it.
        if let Some(write) = proposal
            && matches!(
                write.header.operation_id,
                op::ENTITY_WRITES | op::USER_APPROVAL | op::DEPLOYMENT_MOVE
            )
        {
            use datamodel::{
                codec::Malformed,
                wire::CoreStateLeafValue::{NodeWrapper, SystemConfigWrapper},
            };
            let event = write
                .signing_event(None)
                .map_err(|_| bad("Invalid proposal"))?;
            let permanent = event
                .requires_user_key::<Malformed>(
                    |id| match self.viewer.borrow().edit_leaf(EntityType::Node, id) {
                        Some((_, _, NodeWrapper(n))) => Ok(n.value.unredacted.status),
                        _ => Err(Malformed),
                    },
                    || match self.viewer.borrow().edit_leaf(EntityType::SystemConfig, 1) {
                        Some((_, _, SystemConfigWrapper(c))) => {
                            Ok(c.value.unredacted.settings.auth.public_origin.clone())
                        }
                        _ => Err(Malformed),
                    },
                )
                .map_err(|_| bad("Cannot determine the required signing key"))?;
            if permanent {
                return Ok(Some((ctx, Signer::UserKey)));
            }
        }
        if current(&ctx, session).is_none() {
            self.activate(session, &ctx, assertion).await?;
            ctx = get().await?;
            current(&ctx, session).ok_or_else(|| bad("Missing newly activated signing key"))?;
        }
        Ok(Some((ctx, Signer::TemporaryKey)))
    }

    pub(super) async fn send(
        &self,
        mut w: p::ProposedWrite,
        value: Option<zeroize::Zeroizing<Vec<u8>>>,
        assertion: &Function,
    ) -> Result<JsValue> {
        let op = w.header.operation_id;
        let s = self.identity()?;
        let ctx = self.write_context(&s, assertion, Some(&w)).await?;
        if let Some((c, _)) = &ctx {
            w.header.author_time = c.issued_at;
        }
        let c = &self.client;
        let result = if matches!(op, op::SECRET_MOVE | op::SECRET_VALUE) {
            let mut encrypted = if op == op::SECRET_MOVE {
                let signer = self.release_signer(assertion).await?;
                c.prepare_secret_move(w, &signer, relayed).await
            } else {
                let value = value.ok_or_else(|| bad("Missing secret value"))?;
                c.prepare_secret_value(w, value).await
            }
            .map_err(failure)?;
            if let Some((ctx, _)) = &ctx {
                sign(&mut encrypted.write, Some(&encrypted.parts), ctx, &s)?;
            }
            if op == op::SECRET_MOVE {
                c.secret_move_wire(encrypted).await
            } else {
                c.secret_value_wire(encrypted).await
            }
        } else {
            if let Some((ctx, signer)) = &ctx {
                match signer {
                    Signer::UserKey => Self::endorse(ctx, assertion, &mut w).await?,
                    Signer::TemporaryKey => sign(&mut w, None, ctx, &s)?,
                }
            }
            match op {
                op::ENTITY_WRITES => c.entity_writes(w).await,
                op::DEPLOYMENT_MOVE => c.deployment_move(w).await,
                op::PLAIN_VALUE_MOVE => c.plain_value_move(w).await,
                op::ASSET_MOVE => c.asset_move(w).await,
                op::SECRET_PLACEMENT => c.secret_placement(w).await,
                op::ROTATE_CUSTODIAL_KEYS => c.rotate_custodial_keys(w).await,
                op::REVOKE_LINK => c.revoke_link(w).await,
                op::USER_APPROVAL => c.user_approval(w).await,
                _ => unreachable!(),
            }
        };
        self.received(result.map_err(failure)?)
    }
}
