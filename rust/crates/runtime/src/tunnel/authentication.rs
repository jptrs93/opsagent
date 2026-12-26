use super::*;
use base64ct::{Base64UrlUnpadded, Encoding};
use webauthn_rs_proto as web;

pub(super) fn assertion(v: p::PasskeyAssertion) -> Continuation {
    Continuation::Assertion(Box::new(web::PublicKeyCredential {
        id: Base64UrlUnpadded::encode_string(&v.credential_id),
        raw_id: v.credential_id.into(),
        type_: "public-key".into(),
        extensions: Default::default(),
        response: web::AuthenticatorAssertionResponseRaw {
            client_data_json: v.client_data_json.into(),
            authenticator_data: v.authenticator_data.into(),
            signature: v.signature.into(),
            user_handle: v.user_handle.map(Into::into),
        },
    }))
}

pub(super) fn challenge(v: web::PublicKeyCredentialRequestOptions) -> p::PasskeyOptions {
    p::PasskeyOptions {
        challenge: v.challenge.as_slice().try_into().unwrap(),
        relying_party_id: v.rp_id,
        require_user_verification: v.user_verification == web::UserVerificationPolicy::Required,
    }
}

pub(super) fn session(v: engine::Identity) -> p::SessionInfo {
    let (kind, session_id) = match v.caller {
        Caller::UserSession(id) => (p::SessionKind::User, id),
        Caller::AgentSession(id) => (p::SessionKind::Agent, id),
        Caller::InstanceSession(id) => (p::SessionKind::Instance, id),
        _ => unreachable!("only sessions can be bound"),
    };
    p::SessionInfo {
        kind,
        session_id,
        expires_at: v.expires_at,
        principal_id: v.principal_id,
        cluster: v.cluster,
        write_trust: v.write_trust,
        observed_block: v.observed_block,
    }
}
