//! A human operator using the same signed challenge and credential
//! operations as the browser. Keep both signing keys in memory.
use crate::Result;
use auth::vault;
use client::{Client, msg, payload as p, viewer::Viewer};
use datamodel::{
    Record,
    authority::{self, ProofScheme, WriteProof},
    codec::Malformed,
    entities::core::*,
    operation_id::client::ENABLE_WRITES,
    operations::{EntityType, Mutation},
    wire::{BlockFrame, CoreStateLeafValue as Leaf},
};
use ring::{
    rand::{SecureRandom, SystemRandom},
    signature::{Ed25519KeyPair, KeyPair},
};
use zeroize::Zeroizing;

struct SigningKey {
    id: u64,
    pair: std::sync::Arc<Ed25519KeyPair>,
}

impl SigningKey {
    fn sign(
        &self,
        cluster: &[u8; 32],
        write: &mut p::ProposedWrite,
        parts: Option<&p::CustodialWriteParts>,
    ) {
        let mut proof = WriteProof {
            key_id: self.id,
            scheme: ProofScheme::Ed25519,
            signature: vec![],
        };
        let event = write
            .signing_event(parts)
            .expect("well-formed test proposal");
        let digest = proof
            .challenge(cluster, &event, write.signing_context_hint)
            .expect("canonical proposal");
        proof.signature = self.pair.sign(&digest).as_ref().to_vec();
        write.signature = Some(NonEmptyBytes(proof.encoded()));
    }
}

pub struct Operator {
    client: Client,
    pub session: p::SessionInfo,
    permanent: SigningKey,
    temporary: SigningKey,
}

impl std::ops::Deref for Operator {
    type Target = Client;
    fn deref(&self) -> &Self::Target {
        &self.client
    }
}

/// The signer of the root that holds this phrase, at the cluster with this
/// ID. It verifies control from genesis.
pub fn root_signer(
    client: &Client,
    cluster: [u8; 32],
    phrase: &str,
) -> Result<client::root::Operator> {
    let phrase = vault::Phrase::parse(phrase).ok_or("invalid root phrase")?;
    Ok(client::root::Operator {
        client: client.clone(),
        cluster,
        checkpoint: None,
        keys: vault::RootKeys::of(&phrase),
    })
}

pub async fn admit(client: &Client, name: &str, phrase: &str, root: &str) -> Result {
    let ctx = client
        .auth_methods()
        .await?
        .admin
        .ok_or("missing admin context")?;
    let holder = root_signer(client, ctx.tenant, root)?;
    let user = admin_key::phrase::derive(phrase, &ctx.tenant).ok_or("bad test phrase")?;
    let material = UserKeyMaterial::ExternalSigningKey(ExternalSigningKey {
        public_key: user.public_key().as_ref().try_into()?,
    });
    let mut handle = vec![0; 32];
    SystemRandom::new()
        .fill(&mut handle)
        .map_err(|_| "cannot generate handle")?;
    holder.admit_admin(name, &handle, &material).await?;
    Ok(())
}

pub async fn authenticate(
    client: &Client,
    name: &str,
    phrase: &str,
) -> Result<(p::SessionInfo, Ed25519KeyPair)> {
    use msg::KeyLogin as Step;
    let mut exchange = client.key_login()?;
    let Step::Challenge(c) = exchange.next().await? else {
        return Err("missing challenge".into());
    };
    let key = admin_key::phrase::derive(phrase, &c.tenant).ok_or("invalid test phrase")?;
    let public_key = key.public_key().as_ref().to_vec();
    let digest = authority::login_digest(&c, name, &public_key);
    exchange.send(Step::Proof(p::KeyAssertion {
        username: name.into(),
        public_key,
        signature: key.sign(&digest).as_ref().to_vec(),
    }))?;
    match exchange.next().await? {
        Step::Authenticated(result) if result.session.cluster == c.tenant => {
            Ok((result.session, key))
        }
        Step::Refused(e) => Err(client::Error::Refused(e).into()),
        _ => Err("unexpected login reply".into()),
    }
}

impl Operator {
    pub async fn login(client: Client, name: &str, phrase: &str) -> Result<Self> {
        let (session, pair) = authenticate(&client, name, phrase).await?;
        let ctx = client
            .account()
            .await?
            .signing
            .ok_or("missing credentials")?;
        let parent = ctx
            .credentials
            .iter()
            .find(|key| {
                key.status == UserKeyStatus::Active
                    && matches!(&key.material, UserKeyMaterial::ExternalSigningKey(m)
                    if m.public_key == pair.public_key().as_ref())
            })
            .ok_or("missing permanent key")?;
        let permanent = SigningKey {
            id: parent.id,
            pair: pair.into(),
        };
        let seed = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new())
            .map_err(|_| "cannot generate signing key")?;
        let pair = Ed25519KeyPair::from_pkcs8(seed.as_ref()).map_err(|_| "bad signing key")?;
        let key = UserSigningKey {
            id: 0,
            user_id: session.principal_id,
            user_key_id: permanent.id,
            status: UserSigningKeyStatus::Active,
            public_key: pair.public_key().as_ref().try_into()?,
            lifetime: authority::MAX_USER_KEY_LIFETIME,
        };
        let mut write = session.write(ENABLE_WRITES, ctx.issued_at, [Mutation::Create(key.into())]);
        permanent.sign(&session.cluster, &mut write, None);
        client.enable_writes(write).await?;
        let ctx = client
            .account()
            .await?
            .signing
            .ok_or("missing credentials")?;
        let key = ctx
            .signing_keys
            .iter()
            .find(|k| k.public_key == pair.public_key().as_ref())
            .ok_or("missing temporary key")?;
        Ok(Self {
            client,
            session,
            permanent,
            temporary: SigningKey {
                id: key.id,
                pair: pair.into(),
            },
        })
    }

    pub async fn node_invite(&self, id: u64) -> Result<String> {
        use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
        let ctx = self
            .account()
            .await?
            .signing
            .ok_or("missing signing context")?;
        let key = ctx
            .signing_keys
            .iter()
            .find(|k| k.id == self.temporary.id)
            .ok_or("missing issuer")?;
        let mut seed = Zeroizing::new([0u8; 32]);
        SystemRandom::new()
            .fill(&mut *seed)
            .map_err(|_| "invitation seed")?;
        let pair = Ed25519KeyPair::from_seed_unchecked(&*seed).unwrap();
        let mut create = authority::CopyKey::node_proposal(
            key,
            ctx.issued_at,
            id,
            pair.public_key().as_ref().try_into()?,
        );
        self.temporary
            .sign(&self.session.cluster, &mut create, None);
        let key_id = self.register_link_key(create).await?;
        let bytes = Zeroizing::new(
            [
                self.session.cluster.as_slice(),
                &id.to_be_bytes(),
                &key_id.to_be_bytes(),
                seed.as_slice(),
            ]
            .concat(),
        );
        Ok(URL_SAFE_NO_PAD.encode(&*bytes))
    }

    pub fn release_signer(&self) -> client::ReleaseSigner {
        client::ReleaseSigner {
            cluster: self.session.cluster,
            id: self.temporary.id,
            key: self.temporary.pair.clone(),
        }
    }

    pub async fn entity_writes(&self, mut write: p::ProposedWrite) -> Result<BlockFrame> {
        let event = write.signing_event(None).expect("valid entity write");
        let view =
            Viewer::snapshot(self.client.state_snapshot().await?).expect("valid state snapshot");
        let context = self
            .account()
            .await?
            .signing
            .ok_or("missing signing context")?;
        view.prepare_signing_context(&mut write, &context)
            .map_err(|_| "missing authority head")?;
        let permanent = event
            .requires_user_key::<Malformed>(
                |id| match view.latest(EntityType::Node, id) {
                    Some(Leaf::NodeWrapper(n)) => Ok(n.value.unredacted.status),
                    _ => Err(Malformed),
                },
                || match view.latest(EntityType::SystemConfig, 1) {
                    Some(Leaf::SystemConfigWrapper(c)) => {
                        Ok(c.value.unredacted.settings.auth.public_origin.clone())
                    }
                    _ => Err(Malformed),
                },
            )
            .expect("visible prior state");
        let key = if permanent {
            &self.permanent
        } else {
            &self.temporary
        };
        key.sign(&self.session.cluster, &mut write, None);
        Ok(self.client.entity_writes(write).await?)
    }

    /// The root appoints a cluster administrator. Access to an individual
    /// space then requires a distinct appointment, including in space 1.
    pub async fn appoint_space_admin(&self, space_id: SpaceNumber, at: i64) -> Result {
        let grant = SpaceGrant {
            id: 0,
            name: None,
            disabled: false,
            space_id,
            subjects: SpaceGrantSubjects::AuthzExactUsers(AuthzExactUsers {
                users: vec![self.session.principal_id],
            }),
            terms: SpaceGrantTerms {
                grant: SpaceGrantTermsGrant::SpaceTemplateBinding(SpaceTemplateBinding {
                    template_id: 1,
                    deployments: None,
                    service_accounts: None,
                    sources: None,
                }),
            },
        };
        self.entity_writes(self.session.write(
            datamodel::operation_id::client::ENTITY_WRITES,
            at,
            [Mutation::Create(grant.into())],
        ))
        .await?;
        Ok(())
    }

    pub async fn secret_value(
        &self,
        write: p::ProposedWrite,
        value: Zeroizing<Vec<u8>>,
    ) -> Result<BlockFrame> {
        self.secret_value_wire(self.client.prepare_secret_value(write, value).await?)
            .await
    }

    pub async fn secret_value_wire(&self, mut secret: p::SecretWrite) -> Result<BlockFrame> {
        self.temporary.sign(
            &self.session.cluster,
            &mut secret.write,
            Some(&secret.parts),
        );
        Ok(self.client.secret_value_wire(secret).await?)
    }
}
