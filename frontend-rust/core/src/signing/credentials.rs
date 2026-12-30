//! Permanent key operations stay in this tab. The leader receives a
//! public key during enrolment and a signature for each proof.
use super::*;
use datamodel::entities::core::{ExternalSigningKey, UserKey};
use zeroize::Zeroizing;

#[wasm_bindgen]
pub fn generate_signing_phrase() -> Result<JsValue> {
    let phrase =
        admin_key::phrase::generate().ok_or_else(|| bad("Cannot generate signing phrase"))?;
    Ok(phrase.as_str().into())
}

fn phrase_key(input: &JsValue, tenant: &[u8; 32]) -> Result<Ed25519KeyPair> {
    let text = Zeroizing::new(read::<String>(&get(input, "phrase"))?);
    admin_key::phrase::derive(&text, tenant).ok_or_else(|| bad("Enter a valid signing phrase."))
}

pub(super) async fn enroll(
    input: &JsValue,
    interact: &Function,
    tenant: &[u8; 32],
    request: p::RegistrationOptions,
) -> Result<UserKeyMaterial> {
    if !get(input, "phrase").is_undefined() {
        let key = phrase_key(input, tenant)?;
        return Ok(UserKeyMaterial::ExternalSigningKey(ExternalSigningKey {
            public_key: key.public_key().as_ref().try_into().unwrap(),
        }));
    }
    if request.options.relying_party_id.is_empty() {
        return Err(bad("Passkeys require a public origin."));
    }
    let response = interact.call1(&JsValue::UNDEFINED, &request.js())?;
    let response = JsFuture::from(Promise::resolve(&response)).await?;
    Ok(UserKeyMaterial::WebAuthnKey(
        datamodel::entities::core::WebAuthnKey {
            credential_id: NonEmptyBytes(read(&get(&response, "credentialId"))?),
            public_key: NonEmptyBytes(read(&get(&response, "publicKey"))?),
        },
    ))
}

// Select the parent before constructing a temporary key. The same
// permanent key must sign that proposal and appear in its user_key_id.
pub(super) struct PermanentKey {
    pub id: u64,
    signer: PermanentSigner,
}

enum PermanentSigner {
    Passkey(Vec<u8>),
    Phrase(Ed25519KeyPair),
}

impl PermanentKey {
    pub async fn select(
        ctx: &p::SigningContext,
        assertion: &Function,
        operation: u32,
    ) -> Result<Self> {
        let active = || {
            ctx.credentials
                .iter()
                .filter(|k| k.status == UserKeyStatus::Active)
        };
        let passkeys = Array::new();
        let mut phrase = false;
        for key in active() {
            match &key.material {
                UserKeyMaterial::WebAuthnKey(_) if !ctx.relying_party_id.is_empty() => {
                    let item = pair("id", key.id.js());
                    set(&item, "label", key.label.js());
                    passkeys.push(&item);
                }
                UserKeyMaterial::ExternalSigningKey(_) => phrase = true,
                _ => {}
            }
        }
        if !phrase && passkeys.length() == 0 {
            return Err(bad(
                "No browser signing key is available. Use your native client or request recovery.",
            ));
        }
        let purpose = match operation {
            op::ENABLE_WRITES => "Enable temporary signing in this tab",
            op::REGISTER_USER_KEY => "Approve the new permanent key",
            op::REVOKE_USER_KEY => "Revoke a permanent key",
            op::USER_APPROVAL => "Confirm the account decision",
            _ => "Sign the requested change",
        };
        let options = pair("purpose", purpose.into());
        set(&options, "passkeys", passkeys.into());
        set(&options, "phraseAllowed", phrase.into());
        let selected = assertion.call1(&JsValue::UNDEFINED, &options)?;
        let selected = JsFuture::from(Promise::resolve(&selected)).await?;
        if !get(&selected, "phrase").is_undefined() {
            let signer = phrase_key(&selected, &ctx.tenant)?;
            let id = active()
                .find(|k| {
                    matches!(&k.material, UserKeyMaterial::ExternalSigningKey(m)
                if m.public_key == signer.public_key().as_ref())
                })
                .ok_or_else(|| bad("This phrase does not match an active key on your account."))?
                .id;
            return Ok(Self {
                id,
                signer: PermanentSigner::Phrase(signer),
            });
        }
        let id = read::<u64>(&get(&selected, "id"))?;
        let credential = active()
            .find_map(|k| match &k.material {
                UserKeyMaterial::WebAuthnKey(m) if k.id == id => Some(m.credential_id.0.clone()),
                _ => None,
            })
            .ok_or_else(|| bad("Passkey is no longer active"))?;
        Ok(Self {
            id,
            signer: PermanentSigner::Passkey(credential),
        })
    }

    pub async fn sign(
        self,
        ctx: &p::SigningContext,
        assertion: &Function,
        w: &mut p::ProposedWrite,
    ) -> Result<()> {
        let event = w
            .signing_event(None)
            .map_err(|_| bad("Cannot encode proposal"))?;
        let mut p = proof(self.id);
        let digest = p
            .challenge(&ctx.tenant, &event, w.signing_context_hint)
            .map_err(|_| bad("Invalid proposal"))?;
        match self.signer {
            PermanentSigner::Phrase(key) => p.signature = key.sign(&digest).as_ref().to_vec(),
            PermanentSigner::Passkey(credential) => {
                let challenge = passkey_challenge(&ctx.nonce, &digest);
                let options = pair("challenge", challenge.js());
                set(&options, "relyingPartyId", ctx.relying_party_id.js());
                set(&options, "requireUserVerification", JsValue::TRUE);
                set(&options, "credentialId", credential.js());
                let response = assertion.call1(&JsValue::UNDEFINED, &options)?;
                let verified: p::PasskeyAssertion =
                    read(&JsFuture::from(Promise::resolve(&response)).await?)?;
                if verified.credential_id != credential {
                    return Err(bad("Different passkey selected"));
                }
                p.signature = verified.signature;
                p.scheme = ProofScheme::WebAuthn(WebAuthnAssertion {
                    authenticator_data: verified
                        .authenticator_data
                        .try_into()
                        .map_err(|_| bad("Expected a passkey assertion without extensions"))?,
                    client_data_json: verified.client_data_json,
                });
                let origin = get(&get(&js_sys::global(), "location"), "origin");
                if let Some(origin) = origin.as_string() {
                    p.compress_passkey(&origin, &challenge);
                }
            }
        }
        w.signature = Some(NonEmptyBytes(p.encoded()));
        Ok(())
    }
}

pub(crate) fn account_view(mut account: p::AccountView) -> JsValue {
    let keys = Array::new();
    if let Some(ctx) = account.signing.take() {
        for k in ctx
            .credentials
            .into_iter()
            .filter(|k| k.status == UserKeyStatus::Active && k.user_id == account.user_id)
        {
            let row = pair("id", k.id.js());
            let kind = match k.material {
                UserKeyMaterial::WebAuthnKey(m) => {
                    if let Some(p) = account.passkeys.iter().find(|p| p.id == m.credential_id.0) {
                        set(&row, "createdAt", Date::new(&p.created_at.js()).into());
                        if let Some(last) = p.last_used_at {
                            set(&row, "lastUsedAt", Date::new(&last.js()).into());
                        }
                    }
                    "passkey"
                }
                UserKeyMaterial::ExternalSigningKey(_) => "ed25519",
                UserKeyMaterial::P256SigningKey(_) => "p256",
            };
            set(&row, "kind", kind.into());
            set(&row, "label", k.label.js());
            keys.push(&row);
        }
    }
    let result = account.js();
    set(&result, "keys", keys.into());
    result
}

impl Browser {
    pub(crate) async fn key_login(&self, input: JsValue) -> Result<p::SignedIn> {
        use msg::KeyLogin as Step;
        let username: String = read(&get(&input, "username"))?;
        let phrase = Zeroizing::new(read::<String>(&get(&input, "phrase"))?);
        if !admin_key::phrase::valid(&phrase) {
            return Err(bad("Enter a valid 12-word signing phrase."));
        }
        let mut exchange = self.client.key_login().map_err(failure)?;
        let challenge = match exchange.next().await.map_err(failure)? {
            Step::Challenge(c) => c,
            Step::Refused(e) => return Err(failure(e.into())),
            _ => return Err(bad("Missing sign-in challenge")),
        };
        let key = admin_key::phrase::derive(&phrase, &challenge.tenant)
            .ok_or_else(|| bad("Cannot derive signing key."))?;
        drop(phrase);
        let public_key = key.public_key().as_ref().to_vec();
        let digest = datamodel::authority::login_digest(&challenge, &username, &public_key);
        let proof = p::KeyAssertion {
            username,
            public_key,
            signature: key.sign(&digest).as_ref().to_vec(),
        };
        exchange.send(Step::Proof(proof)).map_err(failure)?;
        match exchange.next().await.map_err(failure)? {
            Step::Authenticated(result) if result.session.cluster == challenge.tenant => Ok(result),
            Step::Refused(e) => Err(failure(e.into())),
            _ => Err(bad("Sign-in could not be verified")),
        }
    }

    pub(crate) async fn register(
        &self,
        input: JsValue,
        interact: &Function,
        assertion: &Function,
    ) -> Result<()> {
        let session = self.identity()?;
        let account = self.client.account().await.map_err(failure)?;
        let ctx = account
            .signing
            .filter(|c| c.tenant == session.cluster && c.write_trust == session.write_trust)
            .ok_or_else(|| bad("Missing signing context"))?;
        let mut challenge = [0; 32];
        SystemRandom::new()
            .fill(&mut challenge)
            .map_err(|_| bad("Cannot generate registration challenge"))?;
        let name = account
            .name
            .unwrap_or_else(|| format!("User {}", session.principal_id));
        let request = p::RegistrationOptions {
            options: p::PasskeyOptions {
                challenge,
                relying_party_id: ctx.relying_party_id.clone(),
                require_user_verification: true,
            },
            relying_party_name: "OpenDeploy".into(),
            user_handle: ctx.user_handle.clone(),
            user_name: name.clone(),
            display_name: name,
            algorithms: vec![-7],
            require_resident_key: true,
            excluded_credential_ids: ctx
                .credentials
                .iter()
                .filter_map(|k| match &k.material {
                    UserKeyMaterial::WebAuthnKey(w) => Some(w.credential_id.0.clone()),
                    _ => None,
                })
                .collect(),
        };
        let key = UserKey {
            id: 0,
            user_id: session.principal_id,
            status: UserKeyStatus::Active,
            material: enroll(&input, interact, &ctx.tenant, request).await?,
            label: read(&get(&input, "label"))?,
        };
        let mut w = session.write(
            op::REGISTER_USER_KEY,
            ctx.issued_at,
            [Mutation::Create(key.into())],
        );
        self.viewer
            .borrow()
            .prepare_signing_context(&mut w, &ctx)
            .map_err(|_| bad("Refresh the account and review the change again."))?;
        Self::endorse(&ctx, assertion, &mut w).await?;
        self.client.register_user_key(w).await.map_err(failure)?;
        Ok(())
    }

    pub(crate) async fn remove_key(&self, id: u64, assertion: &Function) -> Result<()> {
        let session = self.identity()?;
        let ctx = self
            .inventory(&session)
            .await?
            .ok_or_else(|| bad("Missing signing context"))?;
        let active = || {
            ctx.credentials
                .iter()
                .filter(|k| k.user_id == session.principal_id && k.status == UserKeyStatus::Active)
        };
        let mut key = active()
            .find(|k| k.id == id)
            .cloned()
            .ok_or_else(|| bad("This key is no longer active"))?;
        if !active().any(|k| k.id != id) {
            return Err(bad("Add another signing key before removing the last one."));
        }
        key.status = UserKeyStatus::Revoked;
        let mut w = session.write(
            op::REVOKE_USER_KEY,
            ctx.issued_at,
            [Mutation::Update {
                entity: key.into(),
                version: 2,
            }],
        );
        self.viewer
            .borrow()
            .prepare_signing_context(&mut w, &ctx)
            .map_err(|_| bad("Refresh the account and review the change again."))?;
        Self::endorse(&ctx, assertion, &mut w).await?;
        let frame = self.client.revoke_user_key(w).await.map_err(failure)?;
        if current(&ctx, &session).is_some_and(|k| k.user_key_id == id) {
            clear();
        }
        self.received(frame)?;
        Ok(())
    }
}
