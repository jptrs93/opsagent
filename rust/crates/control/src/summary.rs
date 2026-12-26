//! What a decision changed, as the engine needs it to derive the
//! operational effects of the same outer write.
use crate::query::{covers, custody_recipient, guard_recipient, is_member, leader, principal};
use datamodel::control::{
    ControlState, CustodyEntitlementSelectors as Selector, CustodyScopeIdKind as Scope, WriteTrust,
};

/// The difference between the state before a decision and the state after
/// it. Every list is in increasing order of ID.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Transition {
    pub principals_created: Vec<u32>,
    pub principals_deleted: Vec<u32>,
    /// The principals whose signing key was replaced.
    pub principals_rekeyed: Vec<u32>,
    /// Another principal leads.
    pub leader_changed: bool,
    /// The principal that leads afterwards had another signing key before.
    pub leader_rekeyed: bool,
    /// The principals that are leader or standby afterwards and were
    /// neither before.
    pub members_joined: Vec<u32>,
    /// The principals that were leader or standby before and are neither
    /// afterwards.
    pub members_left: Vec<u32>,
    /// Each entitlement that covers less than before.
    pub entitlement_losses: Vec<EntitlementLoss>,
    /// The write trust went from `TrustedLeader` to `VerifiedWrites`.
    pub trust_upgraded: bool,
    pub ca_changed: bool,
    /// The recovery policy names another recipient, or the wrapping key of
    /// a recipient it names was replaced.
    pub recovery_changed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntitlementLoss {
    pub entitlement_id: u32,
    pub principal_id: u32,
    pub deleted: bool,
    /// The entitlement had `AllSpaces` and has it no longer. It then keeps
    /// only the spaces that `kept` selects.
    pub all_spaces: bool,
    /// The scopes it selected one by one and covers no longer.
    pub scopes: Vec<Scope>,
    /// The selectors afterwards. Empty where it was deleted.
    pub kept: Vec<Selector>,
}

impl EntitlementLoss {
    /// True when the entitlement covered the scope before and does not
    /// afterwards.
    pub fn lost(&self, scope: &Scope) -> bool {
        self.scopes.contains(scope)
            || self.all_spaces
                && matches!(scope, Scope::SpaceScope(_))
                && !covers(&self.kept, scope)
    }
}

fn ids(state: &ControlState) -> impl Iterator<Item = u32> {
    state.principals.iter().map(|e| e.value.id)
}

fn members(state: &ControlState) -> impl Iterator<Item = u32> {
    ids(state).filter(|id| is_member(state, *id))
}

pub fn transition(before: &ControlState, after: &ControlState) -> Transition {
    let mut entitlement_losses = Vec::new();
    for entry in &before.custody_entitlements {
        let was = &entry.value;
        let now = after
            .custody_entitlements
            .iter()
            .find(|e| e.value.id == was.id);
        let kept = now.map(|e| e.value.selectors.clone()).unwrap_or_default();
        let has_all = |selectors: &[Selector]| {
            selectors
                .iter()
                .any(|selector| matches!(selector, Selector::AllSpaces(_)))
        };
        let scopes: Vec<Scope> = was
            .selectors
            .iter()
            .filter_map(|selector| match selector {
                Selector::ExactScope(exact) if !covers(&kept, &exact.scope.kind) => {
                    Some(exact.scope.kind.clone())
                }
                _ => None,
            })
            .collect();
        let all_spaces = has_all(&was.selectors) && !has_all(&kept);
        if all_spaces || !scopes.is_empty() {
            entitlement_losses.push(EntitlementLoss {
                entitlement_id: was.id,
                principal_id: was.principal_id,
                deleted: now.is_none(),
                all_spaces,
                scopes,
                kept,
            });
        }
    }
    let leads = leader(after);
    Transition {
        principals_created: ids(after)
            .filter(|id| principal(before, *id).is_none())
            .collect(),
        principals_deleted: ids(before)
            .filter(|id| principal(after, *id).is_none())
            .collect(),
        principals_rekeyed: ids(after)
            .filter(|id| principal(before, *id).is_some_and(|p| Some(p) != principal(after, *id)))
            .collect(),
        leader_changed: leader(before).id != leads.id,
        leader_rekeyed: principal(before, leads.id).is_some_and(|p| p != leads),
        members_joined: members(after)
            .filter(|id| !is_member(before, *id))
            .collect(),
        members_left: members(before)
            .filter(|id| !is_member(after, *id))
            .collect(),
        entitlement_losses,
        trust_upgraded: before.verification.value.write_trust == WriteTrust::TrustedLeader
            && after.verification.value.write_trust == WriteTrust::VerifiedWrites,
        ca_changed: before.cluster_identity.value != after.cluster_identity.value,
        recovery_changed: custody_recipient(before) != custody_recipient(after)
            || guard_recipient(before) != guard_recipient(after),
    }
}
