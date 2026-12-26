//! What a control sequence has used up for good.
use crate::apply::signing_key_laws;
use crate::query::{is_member, leader, principal, root_signers, standbys};
use crate::{Error, hold};
use datamodel::control::{ControlHistory, ControlState, SigningKey};
use datamodel::laws as law;
use std::cmp::Ordering;

fn order(a: &SigningKey, b: &SigningKey) -> Ordering {
    (a.scheme, &a.public_key).cmp(&(b.scheme, &b.public_key))
}

fn has(keys: &[SigningKey], key: &SigningKey) -> bool {
    keys.binary_search_by(|k| order(k, key)).is_ok()
}

fn add(keys: &mut Vec<SigningKey>, key: &SigningKey) {
    if let Err(at) = keys.binary_search_by(|k| order(k, key)) {
        keys.insert(at, key.clone());
    }
}

fn members(state: &ControlState) -> impl Iterator<Item = &SigningKey> {
    [leader(state)]
        .into_iter()
        .chain(standbys(state))
        .map(|p| &p.signing_key)
}

/// The history after a founding decision.
pub(crate) fn found(state: &ControlState) -> ControlHistory {
    let mut history = ControlHistory::default();
    for key in members(state) {
        add(&mut history.seen_member_keys, key);
    }
    history
}

/// The history after a successor, from the history and the state before it.
pub(crate) fn advance(
    history: &ControlHistory,
    before: &ControlState,
    after: &ControlState,
) -> Result<ControlHistory, Error> {
    let mut next = history.clone();
    for entry in &after.principals {
        let now = &entry.value;
        let Some(was) = principal(before, now.id) else {
            continue;
        };
        if was.signing_key == now.signing_key {
            continue;
        }
        hold(
            !is_member(after, now.id) || !has(&history.seen_member_keys, &now.signing_key),
            &law::CONTROL_HISTORY_REKEY_NEEDS_FRESH_KEY,
        )?;
        if has(&history.seen_member_keys, &was.signing_key) {
            add(&mut next.retired_member_keys, &was.signing_key);
        }
    }
    for signer in root_signers(before) {
        if root_signers(after).all(|p| p.signing_key != signer.signing_key) {
            add(&mut next.retired_root_signers, &signer.signing_key);
        }
    }
    let was = before.cluster_identity.value.cluster_ca_fingerprint;
    if was != after.cluster_identity.value.cluster_ca_fingerprint
        && let Err(at) = next.retired_ca_fingerprints.binary_search(&was)
    {
        next.retired_ca_fingerprints.insert(at, was);
    }
    for key in members(after) {
        add(&mut next.seen_member_keys, key);
    }
    laws(after, &next)?;
    Ok(next)
}

/// The constraints between a state and the history that accompanies it.
pub(crate) fn laws(state: &ControlState, history: &ControlHistory) -> Result<(), Error> {
    hold(
        members(state).all(|key| !has(&history.retired_member_keys, key)),
        &law::CONTROL_HISTORY_RETIRED_MEMBER_KEY,
    )?;
    hold(
        root_signers(state).all(|p| !has(&history.retired_root_signers, &p.signing_key)),
        &law::CONTROL_HISTORY_RETIRED_ROOT_KEY,
    )?;
    let fingerprint = &state.cluster_identity.value.cluster_ca_fingerprint;
    hold(
        history
            .retired_ca_fingerprints
            .binary_search(fingerprint)
            .is_err(),
        &law::CONTROL_HISTORY_RETIRED_CA,
    )
}

fn increasing<T>(items: &[T], order: impl Fn(&T, &T) -> Ordering) -> bool {
    items
        .windows(2)
        .all(|pair| order(&pair[0], &pair[1]) == Ordering::Less)
}

/// The laws of a history that replay did not produce.
pub(crate) fn materialised_laws(
    state: &ControlState,
    history: &ControlHistory,
) -> Result<(), Error> {
    let keys = [
        &history.seen_member_keys,
        &history.retired_member_keys,
        &history.retired_root_signers,
    ];
    for key in keys.into_iter().flatten() {
        signing_key_laws(key)?;
    }
    hold(
        increasing(&history.seen_member_keys, order)
            && increasing(&history.retired_member_keys, order)
            && increasing(&history.retired_root_signers, order)
            && increasing(&history.retired_ca_fingerprints, Ord::cmp),
        &law::CONTROL_CONTROL_HISTORY_ORDERED,
    )?;
    hold(
        history
            .retired_member_keys
            .iter()
            .all(|key| has(&history.seen_member_keys, key)),
        &law::CONTROL_CONTROL_HISTORY_RETIRED_WERE_SEEN,
    )?;
    hold(
        members(state).all(|key| has(&history.seen_member_keys, key)),
        &law::CONTROL_HISTORY_MEMBER_KEYS_SEEN,
    )?;
    laws(state, history)
}
