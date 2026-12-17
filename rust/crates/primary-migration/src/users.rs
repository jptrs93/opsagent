//! Users, their passkeys, sessions and invites, and ACME issuance attempts.
use crate::{
    Result,
    access::grant_source,
    convert::{Converter, create},
    entities::label,
    schema::{self as old},
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use datamodel::{
    block::{Mutation, MutationKind},
    entities::{core::*, reported::*},
    operations::Entity,
};
use ring::agreement::{ECDH_P256, EphemeralPrivateKey, UnparsedPublicKey, agree_ephemeral};
use serde_cbor_2::Value as Cbor;

/// A number of the source as the named case of the new enum.
macro_rules! case {
    ($value:expr, $kind:ident { $($name:ident),+ $(,)? }) => {
        match old::$kind::try_from($value) {
            $(Ok(old::$kind::$name) => $kind::$name,)+
            _ => return Err(format!(concat!(stringify!($kind), " {}"), $value).into()),
        }
    };
}

fn text(v: Option<String>) -> Option<NonEmptyString> {
    v.filter(|v| !v.is_empty()).map(NonEmptyString)
}

/// The uncompressed P-256 point of a passkey the Go primary stored: the
/// JSON of its credential, whose public key is a COSE key.
fn public_key(a: &old::WebAuthnCredential) -> Result<Vec<u8>> {
    let credential: serde_json::Value =
        serde_json::from_slice(&a.data).map_err(|_| "invalid WebAuthn credential")?;
    let field = |name: &str| {
        credential[name]
            .as_str()
            .and_then(|v| STANDARD.decode(v).ok())
            .ok_or("invalid WebAuthn credential")
    };
    if a.id.is_empty() || a.id != field("id")? {
        return Err("credential ID mismatch".into());
    }
    let Ok(Cbor::Map(key)) = serde_cbor_2::from_slice(&field("publicKey")?) else {
        return Err("invalid COSE key".into());
    };
    let number = |label: i128| match key.get(&Cbor::Integer(label)) {
        Some(Cbor::Integer(v)) => Some(*v),
        _ => None,
    };
    let bytes = |label: i128| match key.get(&Cbor::Integer(label)) {
        Some(Cbor::Bytes(v)) if v.len() == 32 => Some(v.as_slice()),
        _ => None,
    };
    let (Some(2), Some(-7), Some(1), Some(x), Some(y)) =
        (number(1), number(3), number(-1), bytes(-2), bytes(-3))
    else {
        return Err("expected ES256 P-256 credential".into());
    };
    let point = [&[4], x, y].concat();
    // An agreement refuses a point that is not on the curve.
    let random = ring::rand::SystemRandom::new();
    let own = EphemeralPrivateKey::generate(&ECDH_P256, &random).map_err(|_| "no random")?;
    agree_ephemeral(own, &UnparsedPublicKey::new(&ECDH_P256, &point), |_| ())
        .map_err(|_| "invalid P-256 point")?;
    Ok(point)
}

impl Converter<'_> {
    pub(crate) fn user(&mut self, id: u64, x: old::User) -> Result<LogicalUser> {
        Ok(LogicalUser {
            id,
            name: text(x.name),
            web_authn_id: x.authentication.unwrap_or_default().web_authn_id,
            email: text(x.email),
            password_hash: text(x.password_hash),
            status: case!(
                x.status,
                UserStatus {
                    Active,
                    UnapprovedLocked,
                    RecoveringLocked,
                    Rejected,
                }
            ),
            invite: x.invite,
        })
    }

    /// The user keys a version of a user brings: one for each passkey the
    /// history has not seen, and the revocation of each the user let go.
    /// Counter and last-use updates leave a key as it is.
    pub(crate) fn passkeys(
        &mut self,
        id: u64,
        credentials: &[old::WebAuthnCredential],
        at: i64,
    ) -> Result<Vec<Mutation>> {
        let mut changes = vec![];
        let mut current: Vec<Vec<u8>> = vec![];
        for a in credentials {
            let point = public_key(a).map_err(|e| format!("user {id}: {e}"))?;
            match self.credentials.get(&a.id) {
                Some(k) => {
                    let same = matches!(&k.material, UserKeyMaterial::WebAuthnKey(w) if w.public_key.0 == point);
                    if k.user_id != id || k.revoked_at.is_some() || !same {
                        return Err(format!("user {id}: conflicting or revoked credential").into());
                    }
                }
                None => {
                    self.report.user_keys += 1;
                    let k = UserKey {
                        id: self.report.user_keys,
                        user_id: id,
                        material: UserKeyMaterial::WebAuthnKey(WebAuthnKey {
                            credential_id: NonEmptyBytes(a.id.clone()),
                            public_key: NonEmptyBytes(point),
                        }),
                        revoked_at: None,
                        label: a.label.clone(),
                    };
                    changes.push(create(Entity::from(k.clone())));
                    self.credentials.insert(a.id.clone(), k);
                }
            }
            if current.contains(&a.id) {
                self.report.repeated_credentials += 1;
                continue;
            }
            current.push(a.id.clone());
        }
        for name in self.active.remove(&id).unwrap_or_default() {
            if current.contains(&name) {
                continue;
            }
            let k = self.credentials.get_mut(&name).unwrap();
            k.revoked_at = Some(at);
            let mut change = create(Entity::from(k.clone()));
            change.header.kind = MutationKind::Update;
            change.header.version = 2;
            changes.push(change);
            self.report.revoked_keys += 1;
        }
        self.active.insert(id, current);
        Ok(changes)
    }

    pub(crate) fn user_session(&mut self, id: u64, x: old::UserSession) -> LogicalUserSession {
        LogicalUserSession {
            id,
            session_id: NonEmptyString(x.session_id),
            user_id: x.user_id,
            expires_at: x.expires_at,
            revoked_at: x.revoked_at,
            requesting_address: x.requesting_address,
            user_agent: x.user_agent,
            token_hash: x.token_hash.map(NonEmptyBytes),
            user_key_id: None,
        }
    }

    pub(crate) fn agent_session(
        &mut self,
        id: u64,
        x: old::AgentSession,
    ) -> Result<LogicalAgentSession> {
        Ok(LogicalAgentSession {
            id,
            session_id: NonEmptyString(x.session_id),
            user_id: x.user_id,
            status: case!(
                x.status,
                AgentSessionStatus {
                    Pending,
                    Approved,
                    Rejected,
                    Revoked,
                }
            ),
            approved_at: x.approved_at,
            requesting_address: x.requesting_address,
            approval_code: x.approval_code.map(NonEmptyString),
            token: x.token.map(|t| AgentToken {
                hash: t.hash.map(NonEmptyBytes),
                prefix: NonEmptyString(t.prefix),
                expires_at: t.expires_at,
            }),
            invite: x.invite,
            requested_signing_key: None,
        })
    }

    pub(crate) fn user_invite(&mut self, id: u64, x: old::UserInvite) -> Result<LogicalUserInvite> {
        Ok(LogicalUserInvite {
            id,
            label: label(x.label),
            max_uses: crate::entities::limit(x.max_uses),
            uses: x.uses,
            expires_at: x.expires_at,
            revoked_at: x.revoked_at,
            grants: x
                .grants
                .into_iter()
                .map(|offer| {
                    Ok(match grant_source(Some(offer))? {
                        AuthzGrantGrant::AuthzRules(r) => UserInviteGrants::AuthzRules(r),
                        AuthzGrantGrant::AuthzTemplateGrant(t) => {
                            UserInviteGrants::AuthzTemplateGrant(t)
                        }
                    })
                })
                .collect::<Result<_>>()?,
            link_key: x.link_key,
        })
    }

    pub(crate) fn acme_attempt(
        &mut self,
        id: u64,
        x: old::AcmeIssuanceAttempt,
    ) -> Result<AcmeIssuanceAttempt> {
        Ok(AcmeIssuanceAttempt {
            id,
            hostname: Hostname(x.hostname),
            attempt: PositiveU32(x.attempt),
            method: case!(x.method, AcmeChallenge { Http01, TlsAlpn01 }),
            initiator: x.initiator,
            answering_nodes: x.answering_nodes,
            state: case!(
                x.state,
                AcmeIssuanceState {
                    Requested,
                    ChallengePosted,
                    ChallengeReady,
                    Issued,
                    Failed,
                }
            ),
            challenge: x.challenge.map(|s| AcmeChallengeAnswer {
                token: NonEmptyString(s.token),
                key_authorization: NonEmptyString(s.key_authorization),
            }),
            certificate: match x.certificate {
                Some(s) => Some(AcmeIssuedCertificate {
                    secret: self.secret(s.secret.ok_or("a certificate of no secret")?)?,
                    not_after: s.not_after,
                    not_before: s.not_before,
                    certificate_chain: vec![],
                }),
                None => None,
            },
            failure: x.failure.map(|s| AcmeIssuanceFailure {
                reason: s.reason,
                retry_after: s.retry_after,
            }),
            ready_reports: x
                .ready_reports
                .into_iter()
                .map(|r| AcmeChallengeReadyReport {
                    node: r.node,
                    time: r.time,
                })
                .collect(),
        })
    }
}
