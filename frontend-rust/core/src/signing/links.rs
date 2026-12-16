//! The fragment is never sent to the primary. Only the issuer's public
//! signed key create and the recipient's signed redemption cross the tunnel.
use super::*;
use datamodel::{
    authority::{CopyKey, redemption},
    entities::core::*,
};
use zeroize::Zeroizing;

fn fragment(
    ctx: &p::SigningContext,
    s: &p::SessionInfo,
    proposal: impl FnOnce(&UserSigningKey, [u8; 32]) -> p::AuthoredWrite,
) -> Result<String> {
    let issuer = current(ctx, s).ok_or_else(|| bad("Missing signing key"))?;
    let mut seed = Zeroizing::new([0u8; 32]);
    SystemRandom::new()
        .fill(&mut *seed)
        .map_err(|_| bad("Cannot generate a link"))?;
    let pair = Ed25519KeyPair::from_seed_unchecked(&*seed).unwrap();
    let mut create = proposal(&issuer, pair.public_key().as_ref().try_into().unwrap());
    sign(&mut create, op::ENTITY_WRITES, None, ctx, s)?;
    let bytes = Zeroizing::new([seed.as_slice(), &create.encoded()].concat());
    Ok(format!("signed.{}", URL_SAFE_NO_PAD.encode(&*bytes)))
}

impl Browser {
    pub(crate) async fn copy_link(&self, input: JsValue, assertion: &Function) -> Result<JsValue> {
        let s = self.identity()?;
        let ctx = self
            .context(&s, assertion)
            .await?
            .ok_or_else(|| bad("A signing key is required"))?;
        let id = read(&get(&input, "id"))?;
        let user = read(&get(&input, "userId"))?;
        Ok(fragment(&ctx, &s, |issuer, public| {
            CopyKey::proposal(issuer, ctx.issued_at, id, user, public)
        })?
        .into())
    }

    pub(crate) async fn copy_node_link(
        &self,
        input: JsValue,
        assertion: &Function,
    ) -> Result<JsValue> {
        let s = self.identity()?;
        let ctx = self
            .context(&s, assertion)
            .await?
            .ok_or_else(|| bad("A signing key is required"))?;
        let id = read(&get(&input, "id"))?;
        let ca = read(&get(&input, "ca"))?;
        let token = fragment(&ctx, &s, |issuer, public| {
            CopyKey::node_proposal(issuer, ctx.issued_at, id, ca, public)
        })?;
        let genesis = ctx
            .tenant
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>();
        Ok(format!("{token}.{genesis}").into())
    }

    pub(crate) async fn issue_link(
        &self,
        input: JsValue,
        recovery: bool,
        assertion: &Function,
    ) -> Result<JsValue> {
        let s = self.identity()?;
        let ctx = self
            .context(&s, assertion)
            .await?
            .ok_or_else(|| bad("Missing signing context"))?;
        let (operation, target, expires_at, entity): (
            u32,
            u64,
            i64,
            datamodel::operations::Entity,
        ) = if recovery {
            let user_id = read(&input)?;
            let expires_at = ctx.issued_at + 86_400_000;
            (
                op::CREATE_RECOVERY,
                user_id,
                expires_at,
                UserRecovery::from(LogicalUserRecovery {
                    id: 0,
                    user_id,
                    expires_at,
                    link_key: String::new(),
                    revoked_at: None,
                    redeemed_at: None,
                })
                .into(),
            )
        } else {
            let req: p::Invitation = read(&input)?;
            let expires_at =
                ctx.issued_at + i64::from(req.expires_in_days.unwrap_or(7)) * 86_400_000;
            let grants = req
                .grants
                .into_iter()
                .map(|v| match v {
                    p::InvitationGrants::AuthzRules(r) => UserInviteGrants::AuthzRules(r),
                    p::InvitationGrants::AuthzTemplateGrant(t) => {
                        UserInviteGrants::AuthzTemplateGrant(t)
                    }
                })
                .collect();
            (
                op::CREATE_INVITE,
                0,
                expires_at,
                UserInvite::from(LogicalUserInvite {
                    id: 0,
                    label: req.label,
                    max_uses: Some(PositiveU32(req.max_uses)),
                    uses: 0,
                    expires_at,
                    revoked_at: None,
                    link_key: String::new(),
                    grants,
                })
                .into(),
            )
        };
        let mut write = s.write(ctx.issued_at, [Mutation::Create(entity)]);
        sign(&mut write, operation, None, &ctx, &s)?;
        let id = self
            .client
            .create_signed_link(write)
            .await
            .map_err(failure)?;
        Ok(p::CreatedLink {
            id,
            expires_at,
            token: fragment(&ctx, &s, |issuer, public| {
                CopyKey::proposal(issuer, ctx.issued_at, id, target, public)
            })?,
        }
        .js())
    }

    pub(crate) async fn signed_link(
        &self,
        input: JsValue,
        submit: bool,
        enroll: &Function,
    ) -> Result<JsValue> {
        let raw = read::<String>(&get(&input, "token"))?;
        let invalid = || bad("Invalid signed link");
        let bytes = Zeroizing::new(
            URL_SAFE_NO_PAD
                .decode(raw.strip_prefix("signed.").ok_or_else(invalid)?)
                .map_err(|_| invalid())?,
        );
        let (seed, evidence) = bytes.split_at_checked(32).ok_or_else(invalid)?;
        let create = p::AuthoredWrite::decode(evidence).map_err(|_| invalid())?;
        let c = CopyKey::from_create(&create).map_err(|_| invalid())?;
        let issuer = WriteProof::decode(&create.signature.as_ref().ok_or_else(invalid)?.0)
            .map_err(|_| invalid())?;
        if issuer.key_id != c.issuer_id() || issuer.assertion.is_some() {
            return Err(invalid());
        }
        let proposal = create
            .signing_event(op::ENTITY_WRITES, None)
            .map_err(|_| invalid())?;
        let recovery: bool = read(&get(&input, "recovery"))?;
        if c.operation_id()
            != if recovery {
                op::REDEEM_RECOVERY
            } else {
                op::ACCEPT_INVITE
            }
        {
            return Err(invalid());
        }
        let key = Ed25519KeyPair::from_seed_and_public_key(seed, c.public_key())
            .map_err(|_| invalid())?;
        let ctx = self
            .client
            .check_signed_link(create.clone())
            .await
            .map_err(failure)?;
        ring::signature::UnparsedPublicKey::new(&ring::signature::ED25519, ctx.issuer_key)
            .verify(
                &issuer
                    .challenge(&ctx.tenant, &proposal, None)
                    .map_err(|_| invalid())?,
                &issuer.signature,
            )
            .map_err(|_| invalid())?;
        if !submit {
            return Ok(p::LinkDetails {
                user_name: recovery.then(|| format!("user {}", c.target_user_id())),
            }
            .js());
        }
        let mut nonce = [0u8; 32];
        let mut handle = vec![0; 32];
        let rng = SystemRandom::new();
        rng.fill(&mut handle)
            .and_then(|_| rng.fill(&mut nonce))
            .map_err(|_| bad("Cannot generate a credential challenge"))?;
        let name = if recovery {
            format!("user {}", c.target_user_id())
        } else {
            read::<String>(&get(&input, "name"))?
        };
        let request = p::RegistrationOptions {
            options: p::PasskeyOptions {
                challenge: nonce,
                relying_party_id: ctx.relying_party_id.clone(),
                require_user_verification: true,
            },
            relying_party_name: "OpenDeploy".into(),
            user_handle: handle.clone(),
            user_name: name.clone(),
            display_name: name.clone(),
            algorithms: vec![-7],
            excluded_credential_ids: vec![],
            require_resident_key: true,
        }
        .js();
        let material = super::enrol_public_key(request, enroll).await?;
        if recovery {
            handle.clear();
        }
        let mut write = redemption(
            &c,
            &ctx,
            ctx.issued_at,
            (!recovery).then_some(NonEmptyString(name)),
            handle,
            material,
        )
        .map_err(|_| invalid())?;
        let event = write
            .signing_event(c.operation_id(), None)
            .map_err(|_| invalid())?;
        // Only register the copy after the passkey prompt succeeds. Existing
        // copies return their original ID, including after an interrupted use.
        let id = self
            .client
            .register_link_key(create)
            .await
            .map_err(failure)?;
        let mut proof = proof(id, nonce);
        let hash = proof
            .challenge(&ctx.tenant, &event, None)
            .map_err(|_| invalid())?;
        proof.signature = key.sign(&hash).as_ref().to_vec();
        write.signature = Some(NonEmptyBytes(proof.encoded()));
        Ok(self
            .client
            .submit_signed_link(write)
            .await
            .map_err(failure)?
            .js())
    }
}
