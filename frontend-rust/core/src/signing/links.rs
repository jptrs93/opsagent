//! The seed stays in the fragment. Prove possession of the copy key
//! before reading the target's profile or creating a replacement key.
use super::*;
use datamodel::{
    authority::{CopyKey, redemption},
    entities::core::*,
};
use zeroize::Zeroizing;

enum Link {
    User { target: u64 },
    Agent,
    Node,
}

impl Link {
    fn token(&self, tenant: &[u8; 32], parent: u64, id: u64, seed: &[u8; 32]) -> String {
        let mut bytes = Zeroizing::new(Vec::with_capacity(80));
        bytes.extend_from_slice(tenant);
        if !matches!(self, Self::User { .. }) {
            bytes.extend_from_slice(&parent.to_be_bytes());
        }
        bytes.extend_from_slice(&id.to_be_bytes());
        bytes.extend_from_slice(seed);
        let prefix = match self {
            Self::User { .. } => "signed.",
            Self::Agent => "ai_",
            Self::Node => "",
        };
        // Allocate once so appending the encoded seed cannot leave copies
        // behind when the output buffer grows.
        let mut token = String::with_capacity(prefix.len() + (bytes.len() * 4).div_ceil(3));
        token.push_str(prefix);
        URL_SAFE_NO_PAD.encode_string(&*bytes, &mut token);
        token
    }
}

fn user_copy(raw: &str) -> Option<([u8; 32], u64, Ed25519KeyPair)> {
    let fragment = raw.strip_prefix("signed.")?;
    // Cluster ID, registered key ID and private seed.
    let mut bytes = Zeroizing::new([0u8; 72]);
    if URL_SAFE_NO_PAD.decode_slice(fragment, &mut *bytes).ok()? != bytes.len() {
        return None;
    }
    let cluster = bytes[..32].try_into().ok()?;
    let key_id = u64::from_be_bytes(bytes[32..40].try_into().ok()?);
    if key_id == 0 {
        return None;
    }
    let key = Ed25519KeyPair::from_seed_unchecked(&bytes[40..]).ok()?;
    Some((cluster, key_id, key))
}

impl Browser {
    /// Register a new public key before returning any copy of a link.
    /// Only the URL fragment holds the private seed. IDs use big endian.
    async fn register_copy(
        &self,
        ctx: &p::SigningContext,
        session: &p::SessionInfo,
        parent: u64,
        link: Link,
    ) -> Result<String> {
        let issuer = current(ctx, session).ok_or_else(|| bad("Missing signing key"))?;
        let mut seed = Zeroizing::new([0; 32]);
        SystemRandom::new()
            .fill(&mut *seed)
            .map_err(|_| bad("Cannot generate a link"))?;
        let key = Ed25519KeyPair::from_seed_unchecked(&*seed).unwrap();
        let public = key.public_key().as_ref().try_into().unwrap();
        let at = ctx.issued_at;
        let mut proposal = match link {
            Link::User { target } => CopyKey::proposal(&issuer, at, parent, target, public),
            Link::Agent => CopyKey::agent_proposal(&issuer, at, parent, public),
            Link::Node => CopyKey::node_proposal(&issuer, at, parent, public),
        };
        sign(&mut proposal, None, ctx, session)?;
        let id = self
            .client
            .register_link_key(proposal)
            .await
            .map_err(failure)?;
        if id == 0 {
            return Err(bad("Missing registered link key"));
        }

        Ok(link.token(&ctx.tenant, parent, id, &seed))
    }

    pub(crate) async fn copy_link(&self, input: JsValue, assertion: &Function) -> Result<JsValue> {
        let s = self.identity()?;
        let ctx = self.context(&s, assertion).await?;
        let id = read(&get(&input, "id"))?;
        let target = read(&get(&input, "userId"))?;
        Ok(self
            .register_copy(&ctx, &s, id, Link::User { target })
            .await?
            .into())
    }

    pub(crate) async fn copy_agent_link(&self, id: u64, assertion: &Function) -> Result<JsValue> {
        let s = self.identity()?;
        let ctx = self.context(&s, assertion).await?;
        Ok(self.register_copy(&ctx, &s, id, Link::Agent).await?.into())
    }

    pub(crate) async fn copy_node_link(
        &self,
        input: JsValue,
        assertion: &Function,
    ) -> Result<JsValue> {
        let s = self.identity()?;
        let ctx = self.context(&s, assertion).await?;
        let id = read(&get(&input, "id"))?;
        let token = self.register_copy(&ctx, &s, id, Link::Node).await?;
        let genesis = ctx
            .tenant
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>();
        let result = pair("fragment", token.into());
        set(&result, "genesis", genesis.into());
        Ok(result)
    }

    pub(crate) async fn issue_link(
        &self,
        input: JsValue,
        recovery: bool,
        assertion: &Function,
    ) -> Result<JsValue> {
        let s = self.identity()?;
        let ctx = self.context(&s, assertion).await?;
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
                UserRecovery {
                    id: 0,
                    user_id,
                    expires_at,
                    status: UserRecoveryStatus::Active,
                }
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
                    status: UserInviteStatus::Active,
                    grants,
                })
                .into(),
            )
        };
        let mut write = s.write(operation, ctx.issued_at, [Mutation::Create(entity)]);
        sign(&mut write, None, &ctx, &s)?;
        let id = self
            .client
            .create_signed_link(write)
            .await
            .map_err(failure)?;
        let token = self.register_copy(&ctx, &s, id, Link::User { target }).await.map_err(|_| {
            bad("The link was created, but its copy could not be registered. Choose Copy under Invites to try again.")
        })?;
        Ok(p::CreatedLink {
            id,
            expires_at,
            token,
        }
        .js())
    }

    pub(crate) async fn signed_link(
        &self,
        input: JsValue,
        submit: bool,
        enroll: &Function,
    ) -> Result<JsValue> {
        let raw = Zeroizing::new(read::<String>(&get(&input, "token"))?);
        let invalid = || bad("Invalid signed link");
        let (cluster, key_id, key) = user_copy(&raw).ok_or_else(invalid)?;
        let recovery: bool = read(&get(&input, "recovery"))?;
        let operation_id = if recovery {
            op::REDEEM_RECOVERY
        } else {
            op::ACCEPT_INVITE
        };
        let possession = key.sign(&p::SignedLinkCheck::digest(operation_id, key_id));
        let ctx = self
            .client
            .check_signed_link(p::SignedLinkCheck {
                operation_id,
                key_id,
                proof: possession.as_ref().try_into().unwrap(),
            })
            .await
            .map_err(failure)?;
        let c = &ctx.copy_key;
        if ctx.tenant != cluster
            || c.operation_id() != operation_id
            || c.id() != key_id
            || c.public_key() != key.public_key().as_ref()
        {
            return Err(invalid());
        }
        let user_name = match (&ctx.recovery, recovery) {
            (Some(plan), true) => {
                plan.validate(c).map_err(|_| invalid())?;
                if plan.record.expires_at <= ctx.issued_at {
                    return Err(invalid());
                }
                Some(
                    plan.user
                        .redacted
                        .name
                        .as_ref()
                        .map(|n| n.0.clone())
                        .unwrap_or_else(|| format!("user {}", c.target_user_id())),
                )
            }
            (None, false) => None,
            _ => return Err(invalid()),
        };
        if !submit {
            return Ok(p::LinkDetails { user_name }.js());
        }
        let mut nonce = [0u8; 32];
        let rng = SystemRandom::new();
        rng.fill(&mut nonce)
            .map_err(|_| bad("Cannot generate a credential challenge"))?;
        let (name, handle) = if let (Some(plan), Some(name)) = (&ctx.recovery, user_name) {
            (name, plan.user.redacted.web_authn_id.clone())
        } else {
            let mut handle = vec![0; 32];
            rng.fill(&mut handle)
                .map_err(|_| bad("Cannot generate a user handle"))?;
            (read::<String>(&get(&input, "name"))?, handle)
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
        };
        let material = super::enroll(&input, enroll, &ctx.tenant, request).await?;
        let mut write = redemption(
            c,
            &ctx,
            ctx.issued_at,
            (!recovery).then_some(NonEmptyString(name)),
            handle,
            material,
        )
        .map_err(|_| invalid())?;
        let event = write.signing_event(None).map_err(|_| invalid())?;
        let mut proof = proof(key_id);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_user_copy_recovers_only_the_cluster_and_registered_key() {
        let seed = [4; 32];
        let id = 0x0102_0304_0506_0708;
        let expected = Ed25519KeyPair::from_seed_unchecked(&seed).unwrap();
        for target in [0, 17] {
            let link = Link::User { target };
            let token = link.token(&[1; 32], 9, id, &seed);
            let (tenant, key_id, key) = user_copy(&token).unwrap();
            assert_eq!(tenant, [1; 32]);
            assert_eq!(key_id, id);
            assert_eq!(key.public_key().as_ref(), expected.public_key().as_ref());
            assert!(user_copy(&token[7..]).is_none());
            assert!(user_copy(&token[..token.len() - 1]).is_none());
            assert!(user_copy(&(token + "AA")).is_none());
            assert!(user_copy(&link.token(&[1; 32], 9, 0, &seed)).is_none());
        }
    }

    #[test]
    fn node_and_agent_copies_include_the_parent_and_registered_key() {
        let parent = 0x0102_0304_0506_0708;
        let seed = [7; 32];
        let cluster = [9; 32];
        let agent = Link::Agent.token(&cluster, parent, 3, &seed);
        let node = Link::Node.token(&cluster, parent, 3, &seed);
        let bytes = URL_SAFE_NO_PAD
            .decode(agent.strip_prefix("ai_").unwrap())
            .unwrap();
        assert_eq!(
            bytes,
            [
                cluster.as_slice(),
                &parent.to_be_bytes(),
                &3u64.to_be_bytes(),
                &seed
            ]
            .concat()
        );
        assert_eq!(URL_SAFE_NO_PAD.decode(node).unwrap(), bytes);
        assert!(user_copy(&agent).is_none());
    }
}
