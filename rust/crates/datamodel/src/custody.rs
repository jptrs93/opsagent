//! The scope of a custodial key and the holder of a pair. The model states
//! the scope as a record of the control module and the holder by several
//! unions, and code compares them through one type each.
use crate::{
    control::{
        CustodyScopeId, CustodyScopeIdKind, IngressScope, LeaderScope, RecipientEntry, SpaceScope,
    },
    entities::core::*,
    views::{
        control::{CustodyScopeIdKindView, CustodyScopeIdView},
        core::{CustodianPairHolderView, MintTermsHolderView},
    },
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Scope {
    Space(SpaceNumber),
    Ingress,
    Leader,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Holder {
    Entitlement(u32),
    LeaderAndStandbys,
}

impl From<&CustodyScopeIdKind> for Scope {
    fn from(scope: &CustodyScopeIdKind) -> Self {
        match scope {
            CustodyScopeIdKind::SpaceScope(space) => Self::Space(SpaceNumber(space.id.into())),
            CustodyScopeIdKind::IngressScope(_) => Self::Ingress,
            CustodyScopeIdKind::LeaderScope(_) => Self::Leader,
        }
    }
}

impl From<&CustodyScopeId> for Scope {
    fn from(scope: &CustodyScopeId) -> Self {
        (&scope.kind).into()
    }
}

impl From<Scope> for CustodyScopeIdKind {
    fn from(scope: Scope) -> Self {
        match scope {
            Scope::Space(space) => Self::SpaceScope(SpaceScope {
                id: u32::try_from(space.0).expect("a space number fits 16 bits"),
            }),
            Scope::Ingress => Self::IngressScope(IngressScope {}),
            Scope::Leader => Self::LeaderScope(LeaderScope {}),
        }
    }
}

impl From<Scope> for CustodyScopeId {
    fn from(scope: Scope) -> Self {
        Self { kind: scope.into() }
    }
}

impl From<CustodyScopeIdView<&[u8]>> for Scope {
    fn from(scope: CustodyScopeIdView<&[u8]>) -> Self {
        match scope.kind() {
            CustodyScopeIdKindView::SpaceScope(space) => {
                Self::Space(SpaceNumber(space.id().into()))
            }
            CustodyScopeIdKindView::IngressScope(_) => Self::Ingress,
            CustodyScopeIdKindView::LeaderScope(_) => Self::Leader,
        }
    }
}

macro_rules! holder {
    ($($owned:ident, $view:ident;)+) => {$(
        impl From<&$owned> for Holder {
            fn from(holder: &$owned) -> Self {
                match holder {
                    $owned::CustodyEntitlementId(id) => Self::Entitlement(*id),
                    $owned::LeaderAndStandbys(_) => Self::LeaderAndStandbys,
                }
            }
        }
        impl From<Holder> for $owned {
            fn from(holder: Holder) -> Self {
                match holder {
                    Holder::Entitlement(id) => Self::CustodyEntitlementId(id),
                    Holder::LeaderAndStandbys => Self::LeaderAndStandbys(LeaderAndStandbys {}),
                }
            }
        }
        impl From<$view<'_>> for Holder {
            fn from(holder: $view<'_>) -> Self {
                match holder {
                    $view::CustodyEntitlementId(id) => Self::Entitlement(id),
                    $view::LeaderAndStandbys(_) => Self::LeaderAndStandbys,
                }
            }
        }
    )+};
}

holder! {
    CustodianPairHolder, CustodianPairHolderView;
    MintTermsHolder, MintTermsHolderView;
}

impl Holder {
    pub fn entitlement(self) -> Option<u32> {
        match self {
            Self::Entitlement(id) => Some(id),
            Self::LeaderAndStandbys => None,
        }
    }
}

impl CustodialKey {
    pub fn scope(&self) -> Scope {
        (&self.scope).into()
    }
}

impl CustodianPair {
    pub fn holder(&self) -> Holder {
        (&self.holder).into()
    }
}

impl MintTerms {
    pub fn scope(&self) -> Scope {
        (&self.scope).into()
    }

    pub fn holder(&self) -> Holder {
        (&self.holder).into()
    }
}

impl From<&RecipientEntry> for WrappingKeyRef {
    fn from(recipient: &RecipientEntry) -> Self {
        Self {
            recipient_id: recipient.value.id,
            version: recipient.version,
        }
    }
}

impl Scope {
    /// The scope whose key seals the value of a secret. A system secret
    /// belongs to the leader scope, apart from the certificate keys that
    /// nodes issue through ACME.
    fn of_secret(space: Option<SpaceNumber>, purpose: Option<SystemSecretPurpose>) -> Self {
        match space {
            Some(space) => Self::Space(space),
            None if purpose == Some(SystemSecretPurpose::IngressCertificate) => Self::Ingress,
            None => Self::Leader,
        }
    }
}

impl SystemSecretPurpose {
    pub fn is_internal(self) -> bool {
        matches!(
            self,
            Self::WorkloadCaCertificate | Self::WorkloadCaKey | Self::IngressCertificate
        )
    }
}

impl crate::partitions::unredacted::Secret {
    pub fn scope(&self) -> Scope {
        Scope::of_secret(self.space_id, self.purpose)
    }
}

impl crate::views::unredacted::SecretView<&[u8]> {
    pub fn scope(&self) -> Scope {
        Scope::of_secret(self.space_id(), self.purpose())
    }
}

impl crate::protocols::AcquireRequest {
    /// The entitlement and the key that the request asks a share for.
    pub fn scope_share(&self) -> Option<&crate::protocols::ScopeShare> {
        match &self.request.material {
            crate::protocols::KeyRequestMaterial::ScopeShare(s) => Some(s),
            _ => None,
        }
    }
}
