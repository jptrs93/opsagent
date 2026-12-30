//! The browser and native callers use the same encrypted exchanges.
use crate::{Client, ClusterClient, Error, Message, msg};
use custody::Recipient;
use datamodel::{Record, custody::Scope, entities::core::*, protocols::*, wire::BlockFrame};
use ring::signature::Ed25519KeyPair;
use std::sync::Arc;
use zeroize::Zeroizing;

/// A signing key bound to the cluster ID. User and agent
/// keys have independent IDs. An instance uses its session ID.
#[derive(Clone)]
pub struct ReleaseSigner {
    pub cluster: [u8; 32],
    pub id: u64,
    pub key: Arc<Ed25519KeyPair>,
}

impl std::fmt::Debug for ReleaseSigner {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ReleaseSigner")
            .field("id", &self.id)
            .finish_non_exhaustive()
    }
}

fn now() -> i64 {
    #[cfg(target_arch = "wasm32")]
    {
        js_sys::Date::now() as i64
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as i64
    }
}

/// Use the latest observation on this connection, including write receipts
/// that may arrive before the associated subscription update.
pub(super) fn observed_block(message: &Message) -> Option<u64> {
    let frame = match message {
        Message::Head(msg::Head::Result(h)) | Message::Subscribe(msg::Subscribe::Subscribed(h)) => {
            return h.seq;
        }
        Message::Subscribe(msg::Subscribe::Committed(seq)) => return Some(*seq),
        Message::StateSnapshot(msg::StateSnapshot::Result(v)) => v.block.as_ref()?,
        Message::SubscribeState(msg::SubscribeState::Update(v)) => v.block.as_ref()?,
        Message::SubscribeState(msg::SubscribeState::Snapshot(f)) => f.as_ref(),
        Message::EntityWrites(msg::EntityWrites::Written(f))
        | Message::SecretMove(msg::SecretMove::Written(f))
        | Message::SecretValue(msg::SecretValue::Written(f))
        | Message::RotateCustodialKeys(msg::RotateCustodialKeys::Written(f))
        | Message::AssetMove(msg::AssetMove::Written(f))
        | Message::PlainValueMove(msg::PlainValueMove::Written(f))
        | Message::DeploymentMove(msg::DeploymentMove::Written(f))
        | Message::RevokeLink(msg::RevokeLink::Written(f))
        | Message::RevokeSession(msg::RevokeSession::Written(f))
        | Message::RevokeAgentSession(msg::RevokeAgentSession::Written(f))
        | Message::ApproveAgentKey(msg::ApproveAgentKey::Written(f))
        | Message::RevokeAgentSigningKey(msg::RevokeAgentSigningKey::Written(f))
        | Message::RevokeUserSigningKey(msg::RevokeUserSigningKey::Written(f))
        | Message::UserApproval(msg::UserApproval::Written(f))
        | Message::EnableWrites(msg::EnableWrites::Written(f))
        | Message::RevokeUserKey(msg::RevokeUserKey::Written(f))
        | Message::RegisterUserKey(msg::RegisterUserKey::Written(f)) => f,
        _ => return None,
    };
    Some(frame.block.block_seq.0)
}

impl Client {
    /// Verify from genesis and require continuity with every observation
    /// made on this connection, including concurrent refreshes.
    pub async fn verified_control(&self, cluster: [u8; 32]) -> Result<control::Verified, Error> {
        self.control_from(cluster, None).await
    }

    pub async fn control_from(
        &self,
        cluster: [u8; 32],
        pin: Option<datamodel::wire::CheckpointPin>,
    ) -> Result<control::Verified, Error> {
        use ring::signature::*;
        loop {
            let previous = self
                .0
                .lock()
                .unwrap()
                .as_ref()
                .ok_or(Error::Disconnected)?
                .control
                .clone();
            if previous.as_ref().is_some_and(|v| v.cluster_id != cluster) {
                return Err(Error::Custody);
            }
            let query = ControlQuery {
                checkpoint: if previous.is_none() {
                    pin.clone()
                } else {
                    None
                },
                after: previous.as_ref().map(control::sequence::position),
            };
            let result = self.read_control(query.clone()).await?;
            control::sequence::check_page(&query, &result).map_err(|_| Error::Custody)?;
            let start = previous.as_ref().map(control::sequence::position);
            let current = control::sequence::receive(
                Some(&cluster),
                pin.as_ref(),
                &result.control,
                previous,
                |_| Err("expected a control extension".into()),
                |key, digest, signature| {
                    let algorithm: &dyn VerificationAlgorithm = match key.scheme {
                        datamodel::control::SignatureScheme::Ed25519 => &ED25519,
                        datamodel::control::SignatureScheme::EcdsaP256 => &ECDSA_P256_SHA256_FIXED,
                    };
                    UnparsedPublicKey::new(algorithm, &key.public_key)
                        .verify(digest, signature)
                        .is_ok()
                },
                |_| (),
            )
            .map_err(|_| Error::Custody)?;
            let mut guard = self.0.lock().unwrap();
            let connection = guard.as_mut().ok_or(Error::Disconnected)?;
            // A concurrent reader may already have extended the prefix.
            if connection.control.as_ref().map(control::sequence::position) != start {
                continue;
            }
            connection.control = Some(current.clone());
            if !result.more {
                return Ok(current);
            }
        }
    }

    /// A fresh recipient belongs only to this release. The caller may retain
    /// it to examine the encrypted reply before decrypting the value.
    pub fn release_request(
        &self,
        reference: SecretRef,
        signer: &ReleaseSigner,
        control_head: [u8; 32],
    ) -> Result<(ReleaseRequest, Recipient), Error> {
        let session = self
            .0
            .lock()
            .unwrap()
            .as_ref()
            .ok_or(Error::Disconnected)?
            .session
            .clone()
            .ok_or(Error::Custody)?;
        if session.observed_block == 0 || reference.secret_id == 0 || reference.version.0 == 0 {
            return Err(Error::Custody);
        }
        if signer.cluster != session.cluster || signer.id == 0 {
            return Err(Error::Custody);
        }
        let requester = match session.kind {
            SessionKind::User => Requester::UserSigningKey,
            SessionKind::Agent => Requester::AgentSigningKey,
            SessionKind::Instance | SessionKind::ClusterInstance => {
                if signer.id != session.session_id {
                    return Err(Error::Custody);
                }
                Requester::InstanceSession
            }
        };
        let recipient = Recipient::new().ok_or(Error::Custody)?;
        let mut request = recipient.request(ReleaseContext {
            cluster: session.cluster,
            requester,
            requester_id: signer.id,
            reference,
            expires_at: now().saturating_add(30_000),
            control_head,
            observed_block: session.observed_block,
            instance_id: None,
            purpose: ReleasePurpose::SessionReveal,
        });
        request.signature = signer
            .key
            .sign(&request.digest())
            .as_ref()
            .try_into()
            .map_err(|_| Error::Custody)?;
        Ok((request, recipient))
    }

    /// The value arrives encrypted to a key of this request alone.
    /// Check each contributor against the same verified control state
    /// that the requester signed, even if another request has advanced it.
    pub async fn reveal(
        &self,
        reference: SecretRef,
        signer: &ReleaseSigner,
        signed: impl Fn(
            &datamodel::control::ControlState,
            &CustodyKeyContext,
            &ReleaseContribution,
            &[u8; 32],
        ) -> bool,
    ) -> Result<Vec<u8>, Error> {
        let control = self.verified_control(signer.cluster).await?;
        let (request, recipient) = self.release_request(reference, signer, control.control_head)?;
        let context = request.context.clone();
        let result = self.reveal_secret_wire(request).await?;
        recipient
            .decrypt(context, result.content, |key, contribution, digest| {
                signed(&control.state, key, contribution, digest)
            })
            .ok_or(Error::Custody)
    }

    /// Check a space certificate locally. For system certificates use
    /// check_certificate_wire so the private key stays with the leader.
    pub async fn check_space_certificate(
        &self,
        query: CertificateQuery,
        signer: &ReleaseSigner,
        signed: impl Fn(
            &datamodel::control::ControlState,
            &CustodyKeyContext,
            &ReleaseContribution,
            &[u8; 32],
        ) -> bool,
    ) -> Result<CertificateCheck, Error> {
        let pem = Zeroizing::new(self.reveal(query.secret, signer, signed).await?);
        Ok(
            inspect(&pem, &query.hostname, now()).unwrap_or(CertificateCheck {
                result: CertificateCheckResult::InvalidCertificateOrKey,
                not_after: None,
            }),
        )
    }

    /// Read the established key of a scope.
    pub async fn custodial_key(&self, scope: Scope) -> Result<CustodyKeyContext, Error> {
        let context = self
            .custodial_key_wire(CustodialKeyRequest {
                scope: scope.into(),
            })
            .await?;
        let cluster = self
            .0
            .lock()
            .unwrap()
            .as_ref()
            .ok_or(Error::Disconnected)?
            .session
            .as_ref()
            .ok_or(Error::Custody)?
            .cluster;
        if context.cluster != cluster || context.key.scope() != scope {
            return Err(Error::Custody);
        }
        Ok(context)
    }

    async fn protect(
        &self,
        scope: Scope,
        bytes: Zeroizing<Vec<u8>>,
        origin: [u8; 32],
    ) -> Result<CustodialWriteParts, Error> {
        let key = self.custodial_key(scope).await?;
        custody::encrypt(key, origin, &bytes).ok_or(Error::Custody)
    }

    pub async fn secret_value(
        &self,
        write: ProposedWrite,
        value: Zeroizing<Vec<u8>>,
    ) -> Result<BlockFrame, Error> {
        self.secret_value_wire(self.prepare_secret_value(write, value).await?)
            .await
    }

    /// Encrypt the value to the key of the scope of the secret. The client
    /// signs the ciphertext and inner wrap after encryption.
    pub async fn prepare_secret_value(
        &self,
        write: ProposedWrite,
        value: Zeroizing<Vec<u8>>,
    ) -> Result<SecretWrite, Error> {
        let m = write.mutations.first().ok_or(Error::Custody)?;
        let secret = Secret::decode(m.body.payload.as_deref().ok_or(Error::Custody)?)
            .map_err(|_| Error::Custody)?;
        let origin = write.custody_origin().ok_or(Error::Custody)?;
        let parts = self
            .protect(secret.unredacted.scope(), value, origin)
            .await?;
        Ok(SecretWrite { write, parts })
    }

    pub async fn prepare_secret_move(
        &self,
        write: ProposedWrite,
        signer: &ReleaseSigner,
        signed: impl Fn(
            &datamodel::control::ControlState,
            &CustodyKeyContext,
            &ReleaseContribution,
            &[u8; 32],
        ) -> bool,
    ) -> Result<SecretWrite, Error> {
        let clone = write.mutations.first().ok_or(Error::Custody)?;
        let secret = Secret::decode(clone.body.payload.as_deref().ok_or(Error::Custody)?)
            .map_err(|_| Error::Custody)?;
        let version = write
            .mutations
            .last()
            .unwrap()
            .header
            .version
            .checked_sub(1)
            .ok_or(Error::Custody)?;
        let pin = SecretRef {
            secret_id: clone.header.source_id,
            version: PositiveU32(version),
        };
        let bytes = Zeroizing::new(self.reveal(pin, signer, signed).await?);
        let origin = write.custody_origin().ok_or(Error::Custody)?;
        let parts = self
            .protect(secret.unredacted.scope(), bytes, origin)
            .await?;
        Ok(SecretWrite { write, parts })
    }

    pub async fn generate_secret(
        &self,
        session: &SessionInfo,
        now: i64,
        options: GeneratePassword,
    ) -> Result<BlockFrame, Error> {
        let (write, value) = Self::generated_value(session, now, options)?;
        self.secret_value(write, value).await
    }

    pub fn generated_value(
        session: &SessionInfo,
        now: i64,
        options: GeneratePassword,
    ) -> Result<(ProposedWrite, Zeroizing<Vec<u8>>), Error> {
        if !(16..=4096).contains(&options.length) {
            return Err(Error::Custody);
        }
        let space_id = match options.space {
            GeneratePasswordSpace::SystemSpace(_) => None,
            GeneratePasswordSpace::NamedSpace(v) => Some(SpaceNumber(v.id)),
        };
        let password = Zeroizing::new(
            generate(options.length as usize, options.include_symbols)
                .map_err(|_| Error::Custody)?,
        );
        let write = session.write(
            datamodel::operation_id::client::SECRET_VALUE,
            now,
            crate::files::create_secret(space_id, FileName(options.key), options.directory_id),
        );
        Ok((write, password))
    }
}

impl ClusterClient {
    /// Build a separate request and ephemeral key for every pin. The
    /// leader can only return releases for the exact requests sent.
    /// `signed` checks a contribution of a custodial release as for
    /// `Client::reveal`. `local` checks the ones of a local input.
    pub async fn runtime_inputs(
        &self,
        refs: RuntimeInputRefs,
        make_request: impl Fn(SecretRef, &Recipient) -> Option<ReleaseRequest>,
        local: impl Fn(&Recipient, &ReleaseRequest, LocalInput) -> Option<Vec<u8>>,
        signed: impl Fn(&CustodyKeyContext, &ReleaseContribution, &[u8; 32]) -> bool,
    ) -> Result<RuntimeInputValues, Error> {
        let mut pending = Vec::with_capacity(refs.secrets.len());
        let mut requests = Vec::with_capacity(refs.secrets.len());
        for reference in &refs.secrets {
            let recipient = Recipient::new().ok_or(Error::Custody)?;
            let request = make_request(reference.clone(), &recipient).ok_or(Error::Custody)?;
            requests.push(request.clone());
            pending.push((recipient, request));
        }
        let response = self
            .runtime_inputs_wire(InputRequest { refs, requests })
            .await?;
        if pending.len() != response.secrets.len() {
            return Err(Error::Custody);
        }
        let mut secrets = Vec::with_capacity(pending.len());
        for ((recipient, request), release) in pending.into_iter().zip(response.secrets) {
            if request.context != release.context {
                return Err(Error::Custody);
            }
            let value = match release.released {
                InputReleaseReleased::LocalInput(input) => local(&recipient, &request, *input),
                InputReleaseReleased::CustodialRelease(v) => {
                    recipient.decrypt(release.context, *v, &signed)
                }
            }
            .ok_or(Error::Custody)?;
            secrets.push(SecretValue {
                reference: request.context.reference,
                value,
                certificate_chain: release.certificate_chain,
            });
        }
        Ok(RuntimeInputValues {
            secrets,
            plain_values: response.plain_values,
        })
    }
}
/// Rejection sampling keeps every character equally likely.
fn generate(length: usize, symbols: bool) -> Result<Vec<u8>, getrandom::Error> {
    const CHARS: &[u8] =
        b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789!@#$%^&*-_+=";
    let alphabet = if symbols { CHARS } else { &CHARS[..62] };
    let mut output = Vec::with_capacity(length);
    let mut random = Zeroizing::new([0; 128]);
    while output.len() < length {
        getrandom::fill(random.as_mut())?;
        for &byte in random.iter() {
            let n = byte as usize;
            if n < 256 - 256 % alphabet.len() {
                output.push(alphabet[n % alphabet.len()]);
            }
            if output.len() == length {
                break;
            }
        }
    }
    Ok(output)
}

fn inspect(pem: &[u8], hostname: &str, now: i64) -> Option<CertificateCheck> {
    use rustls::{
        pki_types::{CertificateDer, PrivateKeyDer, ServerName, pem::PemObject},
        sign::CertifiedKey,
    };
    let leaf = CertificateDer::from_pem_slice(pem).ok()?;
    let private = Zeroizing::new(PrivateKeyDer::from_pem_slice(pem).ok()?);
    let key = rustls::crypto::ring::sign::any_supported_type(&private).ok()?;
    CertifiedKey::new(vec![leaf.clone()], key)
        .keys_match()
        .ok()?;
    let (_, x509) = x509_parser::parse_x509_certificate(&leaf).ok()?;
    let end = x509.validity().not_after.timestamp() * 1000;
    let cert = webpki::EndEntityCert::try_from(&leaf).ok()?;
    let result = if !ServerName::try_from(hostname)
        .is_ok_and(|name| cert.verify_is_valid_for_subject_name(&name).is_ok())
    {
        CertificateCheckResult::HostnameNotCovered
    } else if now > end {
        CertificateCheckResult::Expired
    } else {
        CertificateCheckResult::Ok
    };
    Some(CertificateCheck {
        result,
        not_after: Some(end),
    })
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[test]
fn certificate_checks_run_with_the_recovered_key() {
    let cert = rcgen::generate_simple_self_signed(vec!["app.example".into()]).unwrap();
    let other = rcgen::generate_simple_self_signed(vec!["app.example".into()]).unwrap();
    let bundle = |key: &rcgen::KeyPair| cert.cert.pem() + &key.serialize_pem();
    let pem = bundle(&cert.signing_key);
    let check = |name, now| inspect(pem.as_bytes(), name, now).unwrap().result;
    assert_eq!(
        check("app.example", 1_800_000_000_000),
        CertificateCheckResult::Ok
    );
    assert_eq!(
        check("other.example", 1_800_000_000_000),
        CertificateCheckResult::HostnameNotCovered
    );
    assert_eq!(
        check("app.example", i64::MAX),
        CertificateCheckResult::Expired
    );
    assert!(
        inspect(
            bundle(&other.signing_key).as_bytes(),
            "app.example",
            1_800_000_000_000
        )
        .is_none()
    );
}
