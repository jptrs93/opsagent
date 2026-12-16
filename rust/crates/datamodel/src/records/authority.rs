use super::*;
use crate::authority::{WebAuthnAssertion, WriteProof};

record!(WriteProof,key_id:1,nonce:2,signature:3,assertion:4);
record!(WebAuthnAssertion,authenticator_data:1,client_data_json:2);
