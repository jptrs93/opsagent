//! The browser and native callers use the same encrypted exchanges.
use crate::{Client, ClusterClient, Error};
use custody::Recipient;
use datamodel::{Record, entities::core::*, operations::Mutation, protocols::*, wire::BlockFrame};
use zeroize::{Zeroize, Zeroizing};

fn receive(
    recipient: &Recipient,
    context: ReleaseContext,
    released: ReleasedValue,
) -> Result<Vec<u8>, Error> {
    if context.custodial != matches!(&released.content, ReleasedValueContent::CustodialRelease(_)) {
        return Err(Error::Custody);
    }
    match released.content {
        ReleasedValueContent::PrimaryValue(v) => Ok(v.data),
        ReleasedValueContent::CustodialRelease(v) => {
            recipient.decrypt(context, *v).ok_or(Error::Custody)
        }
    }
}

impl Client {
    pub async fn reveal_secret(&self, reference: SecretRef) -> Result<Vec<u8>, Error> {
        let context = self.prepare_reveal(reference.clone()).await?;
        if context.reference != reference || context.purpose != ReleasePurpose::SessionReveal {
            return Err(Error::Custody);
        }
        self.release(context).await
    }
    pub async fn check_certificate(
        &self,
        query: CertificateQuery,
    ) -> Result<CertificateCheck, Error> {
        let context = self.prepare_reveal(query.secret.clone()).await?;
        if context.reference != query.secret || context.purpose != ReleasePurpose::SessionReveal {
            return Err(Error::Custody);
        }
        if !context.custodial {
            return self.check_certificate_wire(query).await;
        }
        let now = context.issued_at;
        let pem = Zeroizing::new(self.release(context).await?);
        Ok(
            inspect(&pem, &query.hostname, now).unwrap_or(CertificateCheck {
                result: CertificateCheckResult::InvalidCertificateOrKey,
                not_after: None,
            }),
        )
    }

    async fn release(&self, context: ReleaseContext) -> Result<Vec<u8>, Error> {
        let recipient = Recipient::new().ok_or(Error::Custody)?;
        let result = self
            .reveal_secret_wire(recipient.request(context.clone()))
            .await?;
        receive(&recipient, context, result)
    }

    async fn protect(
        &self,
        space: SpaceNumber,
        bytes: Zeroizing<Vec<u8>>,
        origin: [u8; 32],
    ) -> Result<CustodialWriteParts, Error> {
        let key = self.custodial_key(space.0).await?;
        if key.key.space_id != Some(space) {
            return Err(Error::Custody);
        }
        custody::encrypt(key, origin, &bytes).ok_or(Error::Custody)
    }

    pub async fn secret_value(&self, write: AuthoredWrite) -> Result<BlockFrame, Error> {
        self.secret_value_wire(self.prepare_secret_value(write).await?)
            .await
    }

    /// The client signs the ciphertext and inner wrap after encryption.
    pub async fn prepare_secret_value(
        &self,
        mut write: AuthoredWrite,
    ) -> Result<SecretWrite, Error> {
        let m = write.mutations.first_mut().ok_or(Error::Custody)?;
        let encoded = m.body.payload.as_mut().ok_or(Error::Custody)?;
        let mut secret = Secret::decode(encoded).map_err(|_| Error::Custody)?;
        let parts = if let Some(space) = secret.unredacted.space_id {
            let value = Zeroizing::new(secret.redacted.value.take().ok_or(Error::Custody)?.0);
            encoded.zeroize();
            *encoded = secret.encoded();
            let origin = write
                .custody_origin(datamodel::operation_id::client::SECRET_VALUE)
                .ok_or(Error::Custody)?;
            Some(self.protect(space, value, origin).await?)
        } else {
            None
        };
        Ok(SecretWrite { write, parts })
    }

    pub async fn secret_move(&self, write: AuthoredWrite) -> Result<BlockFrame, Error> {
        self.secret_move_wire(self.prepare_secret_move(write).await?)
            .await
    }
    pub async fn prepare_secret_move(&self, write: AuthoredWrite) -> Result<SecretWrite, Error> {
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
        let bytes = Zeroizing::new(self.reveal_secret(pin).await?);
        let origin = write
            .custody_origin(datamodel::operation_id::client::SECRET_MOVE)
            .ok_or(Error::Custody)?;
        let parts = self
            .protect(
                secret.unredacted.space_id.ok_or(Error::Custody)?,
                bytes,
                origin,
            )
            .await?;
        Ok(SecretWrite {
            write,
            parts: Some(parts),
        })
    }

    pub async fn generate_secret(
        &self,
        session: &SessionInfo,
        now: i64,
        options: GeneratePassword,
    ) -> Result<BlockFrame, Error> {
        self.secret_value(Self::generated_value(session, now, options)?)
            .await
    }

    pub fn generated_value(
        session: &SessionInfo,
        now: i64,
        options: GeneratePassword,
    ) -> Result<AuthoredWrite, Error> {
        if !(16..=4096).contains(&options.length) {
            return Err(Error::Custody);
        }
        let space_id = match options.space {
            GeneratePasswordSpace::SystemSpace(_) => None,
            GeneratePasswordSpace::NamedSpace(v) => Some(SpaceNumber(v.id)),
        };
        let password = generate(options.length as usize, options.include_symbols)
            .map_err(|_| Error::Custody)?;
        let secret = Secret::from(LogicalSecret {
            id: 0,
            key: FileName(options.key),
            directory_id: options.directory_id,
            space_id,
            sealed: None,
            value: Some(NonEmptyBytes(password)),
        });
        Ok(session.write(now, [Mutation::Create(secret.into())]))
    }
}

impl ClusterClient {
    pub async fn runtime_inputs(
        &self,
        node: u64,
        refs: RuntimeInputRefs,
        local: impl Fn(&Recipient, ReleaseContext, LocalInput) -> Option<Vec<u8>>,
    ) -> Result<RuntimeInputValues, Error> {
        let recipient = Recipient::new().ok_or(Error::Custody)?;
        let response = self
            .runtime_inputs_wire(InputRequest {
                refs: refs.clone(),
                recipient: recipient.destination.clone(),
            })
            .await?;
        if refs.secrets.len() != response.secrets.len() {
            return Err(Error::Custody);
        }
        let mut secrets = Vec::new();
        for (reference, release) in refs.secrets.into_iter().zip(response.secrets) {
            if reference != release.context.reference
                || release.context.requester != Requester::Node
                || release.context.requester_id != node
                || !release.context.custodial
                || release.context.purpose == ReleasePurpose::SessionReveal
                || (release.context.purpose == ReleasePurpose::IngressCertificate)
                    != release.certificate_chain.is_some()
            {
                return Err(Error::Custody);
            }
            let value = match release.released {
                InputReleaseReleased::LocalInput(input) => {
                    local(&recipient, release.context, *input)
                }
                InputReleaseReleased::CustodialRelease(v) => recipient.decrypt(release.context, *v),
            }
            .ok_or(Error::Custody)?;
            secrets.push(SecretValue {
                reference,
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
