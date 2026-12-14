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

pub(super) fn registration(v: p::PasskeyRegistration) -> Continuation {
    Continuation::Registration(Box::new(web::RegisterPublicKeyCredential {
        id: Base64UrlUnpadded::encode_string(&v.credential_id),
        raw_id: v.credential_id.into(),
        type_: "public-key".into(),
        extensions: Default::default(),
        response: web::AuthenticatorAttestationResponseRaw {
            client_data_json: v.client_data_json.into(),
            attestation_object: v.attestation_object.into(),
            transports: Some(
                v.transports
                    .into_iter()
                    .filter_map(|s| s.parse().ok())
                    .collect(),
            ),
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

pub(super) fn options(v: web::PublicKeyCredentialCreationOptions) -> p::RegistrationOptions {
    let selection = v.authenticator_selection.unwrap();
    p::RegistrationOptions {
        options: p::PasskeyOptions {
            challenge: v.challenge.as_slice().try_into().unwrap(),
            relying_party_id: v.rp.id,
            require_user_verification: selection.user_verification
                == web::UserVerificationPolicy::Required,
        },
        relying_party_name: v.rp.name,
        user_handle: v.user.id.to_vec(),
        user_name: v.user.name,
        display_name: v.user.display_name,
        algorithms: v
            .pub_key_cred_params
            .into_iter()
            .map(|a| a.alg as i32)
            .collect(),
        excluded_credential_ids: v
            .exclude_credentials
            .into_iter()
            .flatten()
            .map(|c| c.id.to_vec())
            .collect(),
        require_resident_key: selection.require_resident_key,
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
    }
}

pub(super) fn agent(v: crate::access::AgentCredential) -> p::AgentCredential {
    p::AgentCredential {
        session_id: v.session_id,
        credential: p::Credential {
            secret: v.credential.0.clone(),
        },
        expires_at: v.expires_at,
    }
}
