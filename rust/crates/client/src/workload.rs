//! A workload keeps its Ed25519 key for exactly one instance session.
use crate::payload::{Credential, CustodialWriteParts, ProposedWrite, SessionInfo};
use datamodel::{
    Record,
    authority::WriteProof,
    block::EventHeaderSession,
    codec::Reader,
    entities::core::NonEmptyBytes,
    operations::Mutation,
    wire::{InstanceSessionGranted, InstanceSessionRequest},
};
use ring::{
    digest,
    signature::{Ed25519KeyPair, KeyPair},
};
use std::{io, path::Path, sync::Arc, time::Duration};
use zeroize::Zeroizing;

pub struct Session {
    grant: InstanceSessionGranted,
    secret: Zeroizing<String>,
    key: Arc<Ed25519KeyPair>,
}

impl std::fmt::Debug for Session {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Session")
            .field("id", &self.grant.session_id)
            .finish_non_exhaustive()
    }
}

fn random() -> io::Result<[u8; 32]> {
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes).map_err(|_| io::Error::other("workload randomness unavailable"))?;
    Ok(bytes)
}

impl Session {
    /// Use OPENDEPLOY_SESSION_SOCK_PATH inside the container. Renew by
    /// requesting a new session, which also rotates the signing key.
    pub async fn request(socket: impl AsRef<Path>) -> io::Result<Self> {
        let seed = Zeroizing::new(random()?);
        let key = Ed25519KeyPair::from_seed_unchecked(seed.as_slice())
            .map_err(|_| io::Error::other("could not generate workload key"))?;
        let secret = Zeroizing::new(hex::encode(random()?));
        let request = InstanceSessionRequest {
            secret_sha256: digest::digest(&digest::SHA256, secret.as_bytes())
                .as_ref()
                .try_into()
                .unwrap(),
            signing_public_key: key.public_key().as_ref().try_into().unwrap(),
        };
        let response = reqwest::Client::builder()
            .unix_socket(socket.as_ref().to_owned())
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(30))
            .build()
            .map_err(io::Error::other)?
            .post("http://session/v1/instance-session")
            .header("Content-Type", "application/x-protobuf")
            .body(request.encoded())
            .send()
            .await
            .and_then(reqwest::Response::error_for_status)
            .map_err(io::Error::other)?
            .bytes()
            .await
            .map_err(io::Error::other)?;
        // The socket encodes the selected reply arm directly as protobuf.
        let mut reader = Reader::new(&response);
        let invalid = |_| io::Error::other("invalid instance session reply");
        let bytes = reader
            .len_field(1)
            .map_err(invalid)?
            .ok_or_else(|| io::Error::other("instance session unavailable"))?;
        reader.finish().map_err(invalid)?;
        let grant = InstanceSessionGranted::decode(bytes).map_err(invalid)?;
        if grant.session_id == 0 || grant.service_account.id() == 0 {
            return Err(io::Error::other("node did not grant a signing session"));
        }
        Ok(Self {
            grant,
            secret,
            key: Arc::new(key),
        })
    }

    pub fn grant(&self) -> &InstanceSessionGranted {
        &self.grant
    }

    /// Resume the API session with this bearer. The private key stays local.
    pub fn credential(&self) -> Credential {
        Credential {
            secret: format!("s_{}.{}", self.grant.session_id, self.secret.as_str()).into_bytes(),
        }
    }

    pub fn release_signer(&self) -> crate::ReleaseSigner {
        crate::ReleaseSigner {
            cluster: self.grant.tenant,
            id: self.grant.session_id,
            key: self.key.clone(),
        }
    }

    pub fn write(
        &self,
        info: &SessionInfo,
        operation: u32,
        at: i64,
        changes: impl IntoIterator<Item = Mutation>,
    ) -> io::Result<ProposedWrite> {
        if info.cluster != self.grant.tenant {
            return Err(io::Error::other("session belongs to another cluster"));
        }
        let mut write = info.write(operation, at, changes);
        self.sign(&mut write, None)?;
        Ok(write)
    }

    /// For a prepared secret write, include its custody evidence in the challenge.
    pub fn sign(
        &self,
        write: &mut ProposedWrite,
        parts: Option<&CustodialWriteParts>,
    ) -> io::Result<()> {
        let account = &self.grant.service_account;
        if write.header.author_kind != account.author_kind()
            || write.header.author != account.id()
            || write.header.session
                != Some(EventHeaderSession::InstanceSessionId(self.grant.session_id))
        {
            return Err(io::Error::other("write belongs to another session"));
        }
        let mut proof = WriteProof {
            key_id: self.grant.session_id,
            scheme: datamodel::authority::ProofScheme::Ed25519,
            signature: vec![],
        };
        let digest = write
            .signing_event(parts)
            .and_then(|event| {
                proof.challenge(&self.grant.tenant, &event, write.signing_context_hint)
            })
            .map_err(|_| io::Error::other("invalid workload proposal"))?;
        proof.signature = self.key.sign(&digest).as_ref().to_vec();
        write.signature = Some(NonEmptyBytes(proof.encoded()));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::payload::SessionKind;
    use datamodel::{
        block::AuthorKind,
        entities::core::{Label, ServiceAccountRef, Space, SpaceNumber},
        operation_id::client::ENTITY_WRITES,
    };
    use ring::signature::{ED25519, UnparsedPublicKey};
    use tokio::{
        io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
        net::UnixListener,
    };

    #[tokio::test]
    async fn socket_rotates_keys_and_only_the_bound_session_can_sign() {
        let path =
            std::env::temp_dir().join(format!("opd-{}.sock", hex::encode(&random().unwrap()[..6])));
        let listener = UnixListener::bind(&path).unwrap();
        let server = tokio::spawn(async move {
            let mut requests = vec![];
            for id in 1..=2 {
                let (stream, _) = listener.accept().await.unwrap();
                let mut stream = BufReader::new(stream);
                let mut line = String::new();
                stream.read_line(&mut line).await.unwrap();
                assert_eq!(line, "POST /v1/instance-session HTTP/1.1\r\n");
                let mut length = None;
                loop {
                    line.clear();
                    assert_ne!(stream.read_line(&mut line).await.unwrap(), 0);
                    if line == "\r\n" {
                        break;
                    }
                    if let Some(len) = line.to_ascii_lowercase().strip_prefix("content-length: ") {
                        length = Some(len.trim().parse::<usize>().unwrap());
                    }
                }
                assert_eq!(length, Some(68));
                let mut bytes = [0; 68];
                stream.read_exact(&mut bytes).await.unwrap();
                requests.push(InstanceSessionRequest::decode(&bytes).unwrap());
                // Literal socket layout produced by the reconciler. The reply
                // arm wraps the grant. Both accounts have ID 4.
                let mut reply = vec![10, 46, 8, id, 16, 224, 168, 1, 42, 32];
                reply.extend([9; 32]);
                reply.extend([50, 4, 10, 2, if id == 1 { 8 } else { 16 }, 4]);
                let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n", reply.len());
                stream.get_mut().write_all(head.as_bytes()).await.unwrap();
                stream.get_mut().write_all(&reply).await.unwrap();
            }
            requests
        });
        let first = Session::request(&path).await.unwrap();
        let next = Session::request(&path).await.unwrap();
        let requests = server.await.unwrap();
        std::fs::remove_file(path).unwrap();
        assert_eq!(first.grant().renew_after_seconds, 21600);
        assert_eq!(first.grant().service_account, ServiceAccountRef::space(4));
        assert_eq!(next.grant().service_account, ServiceAccountRef::cluster(4));
        assert_ne!(
            requests[0].signing_public_key,
            requests[1].signing_public_key
        );
        let token = first.credential();
        let secret = token.secret.strip_prefix(b"s_1.").unwrap();
        assert_eq!(
            requests[0].secret_sha256,
            digest::digest(&digest::SHA256, secret).as_ref()
        );
        let info = SessionInfo {
            cluster: [9; 32],
            write_trust: datamodel::control::WriteTrust::TrustedLeader,
            observed_block: 0,
            kind: SessionKind::Instance,
            session_id: 1,
            principal_id: 4,
            expires_at: 500,
        };
        let create = Mutation::Create(
            Space {
                id: SpaceNumber(0),
                name: Label("builder".into()),
            }
            .into(),
        );
        let other = SessionInfo {
            cluster: [8; 32],
            ..info
        };
        assert!(
            first
                .write(&other, ENTITY_WRITES, 23, [create.clone()])
                .is_err()
        );
        let cluster = SessionInfo {
            kind: SessionKind::ClusterInstance,
            session_id: 2,
            ..info
        };
        let cluster_write = next
            .write(&cluster, ENTITY_WRITES, 23, [create.clone()])
            .unwrap();
        assert_eq!(
            cluster_write.header.author_kind,
            AuthorKind::ClusterServiceAccount
        );
        let mut write = first.write(&info, ENTITY_WRITES, 23, [create]).unwrap();
        assert_eq!(write.header.author_kind, AuthorKind::SpaceServiceAccount);
        let mut swapped = write.clone();
        swapped.header.author_kind = AuthorKind::ClusterServiceAccount;
        assert!(first.sign(&mut swapped, None).is_err());
        swapped.header.author_kind = AuthorKind::SpaceServiceAccount;
        swapped.header.author = 5;
        assert!(first.sign(&mut swapped, None).is_err());
        assert!(next.sign(&mut write, None).is_err());
        assert_eq!(write.header.operation_id, ENTITY_WRITES);
        let proof = WriteProof::decode(&write.signature.as_ref().unwrap().0).unwrap();
        let event = write.signing_event(None).unwrap();
        let hash = proof.challenge(&[9; 32], &event, None).unwrap();
        let public = UnparsedPublicKey::new(&ED25519, requests[0].signing_public_key);
        public.verify(&hash, &proof.signature).unwrap();
        let mut changed = write.clone();
        changed.header.operation_id = datamodel::operation_id::client::DEPLOYMENT_MOVE;
        let event = changed.signing_event(None).unwrap();
        let hash = proof.challenge(&[9; 32], &event, None).unwrap();
        assert!(public.verify(&hash, &proof.signature).is_err());
        first.sign(&mut write, None).unwrap();
        let second = WriteProof::decode(&write.signature.as_ref().unwrap().0).unwrap();
        assert_eq!(proof, second);
        let context = Some([7; 32]);
        write.signing_context_hint = context;
        first.sign(&mut write, None).unwrap();
        let signed = WriteProof::decode(&write.signature.as_ref().unwrap().0).unwrap();
        write.signing_context_hint = None;
        let event = write.signing_event(None).unwrap();
        let hash = signed.challenge(&[9; 32], &event, context).unwrap();
        public.verify(&hash, &signed.signature).unwrap();
        assert_ne!(proof.signature, signed.signature);
    }
}
