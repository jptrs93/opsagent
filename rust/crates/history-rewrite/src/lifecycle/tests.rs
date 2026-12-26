use super::*;
use datamodel::{entities::core::UserRecovery, operations::Entity};

fn split(hidden: &[u8], visible: &[u8]) -> Vec<u8> {
    let mut payload = Vec::new();
    codec::put_len_field(&mut payload, 2, hidden);
    codec::put_len_field(&mut payload, 3, visible);
    payload
}

fn converted(ty: T, old: &[u8]) -> Vec<u8> {
    let new = convert(ty as u32, old).unwrap().unwrap();
    assert_eq!(Entity::decode(ty as u32, &new).unwrap().encoded(), new);
    new
}

#[test]
fn a_root_key_stops_the_conversion() {
    assert_eq!(
        convert(crate::legacy::ROOT_KEY, &[]),
        Err(crate::legacy::NOT_WRITTEN)
    );
}

#[test]
fn node_invites_keep_the_label_and_budget_but_discard_the_bearer() {
    let mut hidden = Vec::new();
    codec::put_len_field(&mut hidden, 2, b"rack-1");
    let label = hidden.clone();
    codec::put_len_field(&mut hidden, 7, b"old bearer");
    let visible = [8, 1, 24, 5, 32, 2];
    let rewritten = converted(T::NodeInvite, &split(&hidden, &visible));
    assert_eq!(rewritten, split(&label, &[8, 1, 24, 5, 32, 2, 48, 1]));
}

#[test]
fn agent_invite_keeps_the_parent_policy_for_new_copies() {
    use datamodel::entities::core::{AgentSessionInvite, AgentSessionInviteStatus};
    let mut hidden = Vec::new();
    codec::put_len_field(&mut hidden, 2, b"ci");
    codec::put_len_field(&mut hidden, 8, b"legacy bearer");
    let mut visible = vec![8, 1, 24, 5, 32, 2];
    codec::put_varint_field(&mut visible, 5, codec::zigzag(90_000));
    codec::put_varint_field(&mut visible, 7, 42);
    let rewritten = converted(T::AgentSessionInvite, &split(&hidden, &visible));
    let invite = AgentSessionInvite::decode(&rewritten).unwrap();
    assert_eq!(invite.redacted.label.unwrap().0, "ci");
    let policy = invite.unredacted;
    assert_eq!(policy.user_id, 42);
    assert_eq!(policy.max_uses.unwrap().0, 5);
    assert_eq!(policy.uses, 2);
    assert_eq!(policy.expires_at, 90_000);
    assert_eq!(policy.status, AgentSessionInviteStatus::Active);
}

#[test]
fn a_timestamp_is_never_interpreted_as_an_enum() {
    for ty in [T::AgentSessionInvite, T::NodeInvite, T::UserInvite] {
        let mut visible = vec![8, 1];
        let tag = if ty == T::NodeInvite { 7 } else { 8 };
        let mut hidden = vec![];
        codec::put_len_field(&mut hidden, tag, b"key");
        let mut expected = visible.clone();
        codec::put_varint_field(&mut expected, 6, 1);
        assert_eq!(
            converted(ty, &split(&hidden, &visible)),
            split(&[], &expected)
        );
        // Encoded -1 has the same bytes as Active@1. Even zero is present.
        for time in [-1, 0, 1, 1_000_000] {
            visible.truncate(2);
            codec::put_varint_field(&mut visible, 6, codec::zigzag(time));
            assert_eq!(
                converted(ty, &split(&hidden, &visible)),
                split(&[], &[8, 1, 48, 2])
            );
        }
    }
}

#[test]
fn a_user_session_keeps_its_lifetime_through_revocation() {
    let activated = 1000;
    let convert_session = |state: &mut Lifecycle, time, expiry, revoked| {
        let mut visible = vec![8, 1, 18, 1, b'u', 24, 2];
        codec::put_varint_field(&mut visible, 4, codec::zigzag(expiry));
        if revoked {
            codec::put_varint_field(&mut visible, 5, codec::zigzag(time));
        }
        let mut updated = converted(T::UserSession, &split(&[66, 1, 7], &visible));
        state.user_session(1, time, &mut updated)?;
        Ok::<_, &'static str>(UserSession::decode(&updated).unwrap().unredacted)
    };
    let mut state = Lifecycle::default();
    assert!(convert_session(&mut state, activated, activated, false).is_err());
    assert!(convert_session(&mut state, activated, 1200, true).is_err());
    let session = convert_session(&mut state, activated, 1200, false).unwrap();
    assert_eq!(session.lifetime, 200);
    let revoked = convert_session(&mut state, 1300, 1200, true).unwrap();
    assert_eq!(revoked.status, UserSessionStatus::Revoked);
    assert_eq!(revoked.lifetime, session.lifetime);
    let capped = convert_session(&mut state, activated, i64::MAX, false).unwrap();
    assert_eq!(capped.lifetime, MAX_USER_SESSION_LIFETIME);
}

#[test]
fn recovery_cannot_be_both_revoked_and_redeemed() {
    let recovery = |times: &[u8]| split(&[], &[&[8, 1][..], times].concat());
    for (times, expected) in [
        (&[][..], UserRecoveryStatus::Active),
        (&[32, 2], UserRecoveryStatus::Revoked),
        (&[40, 4], UserRecoveryStatus::Redeemed),
    ] {
        let old = recovery(times);
        let record = UserRecovery::decode(&converted(T::UserRecovery, &old)).unwrap();
        assert_eq!(record.status, expected);
    }
    assert_eq!(
        convert(T::UserRecovery as u32, &recovery(&[32, 2, 40, 4])),
        Err("recovery is both revoked and redeemed")
    );
}

#[test]
fn only_approved_sessions_with_a_token_become_active() {
    use AgentSessionStatus::*;
    for (status, token, expected) in [
        (1, false, Pending),
        (2, false, Approved),
        (2, true, Active),
        (3, false, Rejected),
        (4, false, Revoked),
        (4, true, Revoked),
    ] {
        let mut visible = vec![8, 1, 18, 1, b'a', 24, 2, 32, status];
        if matches!(status, 2 | 4) {
            codec::put_varint_field(&mut visible, 5, codec::zigzag(55));
        }
        let mut hidden = vec![];
        if token {
            codec::put_len_field(&mut visible, 8, &[18, 1, b't', 24, 92]);
            codec::put_len_field(&mut hidden, 8, &[10, 1, 9]);
        }
        let old = split(&hidden, &visible);
        let updated = converted(T::AgentSession, &old);
        let session = AgentSession::decode(&updated).unwrap();
        assert_eq!(session.unredacted.status, expected);
        assert_eq!(session.unredacted.token.is_some(), token);
        assert_eq!(crate::legacy::split(&updated).unwrap().0, hidden);
    }
}

#[test]
fn activation_never_extends_the_original_deadline() {
    let activated = 1_000;
    let lifetime = |expiry| {
        let mut visible = vec![8, 1, 18, 1, b'a', 24, 2, 32, 2, 40, 20];
        let mut token = vec![18, 1, b't'];
        codec::put_varint_field(&mut token, 3, codec::zigzag(expiry));
        codec::put_len_field(&mut visible, 8, &token);
        let old = split(&[66, 3, 10, 1, 9], &visible);
        let mut updated = converted(T::AgentSession, &old);
        Lifecycle::default().token(1, activated, &mut updated)?;
        let session = AgentSession::decode(&updated).unwrap();
        Ok::<_, &'static str>(session.unredacted.token.unwrap().lifetime)
    };
    assert!(lifetime(activated).is_err());
    assert_eq!(lifetime(activated + 1), Ok(1));
    assert_eq!(lifetime(i64::MAX), Ok(MAX_AGENT_LIFETIME));
}
