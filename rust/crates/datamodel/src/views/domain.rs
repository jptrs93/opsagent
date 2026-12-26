//! What the owned records answer about themselves, for a view.
use super::*;

/// The view of a record that this process holds.
pub fn of<T: ViewRecord>(record: &T) -> T::View {
    T::trusted(record.encoded().into()).expect("encoded record")
}

impl unredacted::NodeView<&[u8]> {
    pub fn signed_by(&self, key: &c::NodeSigningKey) -> bool {
        let held = self.signing_key();
        held.scheme() == key.scheme && held.public_key() == key.public_key.0
    }
}

impl<'a> core::DeploymentSpecView<'a> {
    pub fn as_container(&self) -> core::ContainerSpecView<&'a [u8]> {
        let Self::ContainerSpec(spec) = self;
        *spec
    }
}

impl<'a> unredacted::DeploymentSpecView<'a> {
    pub fn as_container(&self) -> unredacted::ContainerSpecView<&'a [u8]> {
        let Self::ContainerSpec(spec) = self;
        *spec
    }
}

impl<'a> redacted::DeploymentSpecView<'a> {
    pub fn as_container(&self) -> redacted::ContainerSpecView<&'a [u8]> {
        let Self::ContainerSpec(spec) = self;
        *spec
    }
}

impl core::ListenAddressView<&[u8]> {
    pub fn ip(&self) -> Option<std::net::IpAddr> {
        use super::core::ListenAddressAddressView::*;
        match self.address() {
            AnyAddress(_) => None,
            IPv4Address(a) => Some(a.octets().into()),
            IPv6Address(a) => Some(a.octets().into()),
        }
    }

    pub fn overlaps(&self, other: &Self) -> bool {
        self.port() == other.port()
            && match (self.ip(), other.ip()) {
                (Some(a), Some(b)) => {
                    a == b
                        || a.is_ipv4() == b.is_ipv4() && (a.is_unspecified() || b.is_unspecified())
                }
                _ => true,
            }
    }
}

impl<'a> unredacted::NodeView<&'a [u8]> {
    pub fn worker(&self) -> bool {
        self.capabilities().containers().is_some()
    }

    pub fn proxy(&self) -> Option<core::ProxyReleaseView<&'a [u8]>> {
        self.capabilities().containers()?.proxy()
    }

    pub fn profile_reference(&self) -> Option<core::NodeProfileReferenceView<&'a [u8]>> {
        match self.profile()? {
            unredacted::NodeProfileChoiceView::NodeProfileReference(r) => Some(r),
            unredacted::NodeProfileChoiceView::InlineNodeProfile(_) => None,
        }
    }
}

impl core::CustodialKeyView<&[u8]> {
    pub fn public_key(&self) -> Option<[u8; 32]> {
        use super::core::CustodialKeyStateView::*;
        match self.state() {
            Pending(_) => None,
            Established(k) => Some(k.public_key()),
        }
    }
}

impl<'a> core::IngressView<&'a [u8]> {
    /// See [`c::Ingress::deployment_id`].
    pub fn deployment_id(&self) -> Option<u64> {
        use super::core::IngressConfigView::*;
        match self.config() {
            HttpsConfig(h) => h.routes().first().map(|r| r.target().deployment_id()),
            TlsPassthroughConfig(t) => Some(t.target().deployment_id()),
        }
    }

    /// See [`c::Ingress::host_ports`].
    pub fn host_ports(&self) -> impl Iterator<Item = c::Port> {
        use super::core::IngressConfigView::*;
        let (first, second) = match self.config() {
            HttpsConfig(_) => (c::Port(443), Some(c::Port(80))),
            TlsPassthroughConfig(t) => (t.host_port().unwrap_or(c::Port(443)), None),
        };
        std::iter::once(first).chain(second)
    }

    pub fn acme_method(&self) -> Option<c::AcmeChallenge> {
        let core::IngressConfigView::HttpsConfig(h) = self.config() else {
            return None;
        };
        match h.cert_source() {
            None => Some(c::AcmeChallenge::Http01),
            Some(core::HttpsConfigCertSourceView::AcmeCertSource(s)) => Some(s.challenge()),
            Some(core::HttpsConfigCertSourceView::SecretCertSource(_)) => None,
        }
    }

    pub fn certificate_secret(&self) -> Option<core::SecretRefView<&'a [u8]>> {
        if let core::IngressConfigView::HttpsConfig(h) = self.config()
            && let Some(core::HttpsConfigCertSourceView::SecretCertSource(s)) = h.cert_source()
        {
            Some(s.secret())
        } else {
            None
        }
    }
}

fn distinct<'a, T, const N: usize>(values: impl Iterator<Item = View<T, &'a [u8], N>>) -> bool {
    let mut seen = std::collections::HashSet::new();
    values.into_iter().all(|v| seen.insert(v.bytes()))
}

impl core::DeploymentDependenciesView<&[u8]> {
    pub fn distinct(&self) -> bool {
        distinct(self.secrets())
            && distinct(self.plain_values())
            && distinct(self.assets())
            && distinct(self.addresses())
            && distinct(self.volumes())
    }
}

fn take(index: u32, next: &mut usize, len: usize) -> bool {
    let index = index as usize;
    if index > *next || index >= len {
        return false;
    }
    if index == *next {
        *next += 1;
    }
    true
}

impl core::DeploymentView<&[u8]> {
    pub fn exact_dependencies(&self) -> bool {
        use super::core::ContainerRuntimeEnvVarsView::*;
        let d = self.unredacted().dependencies();
        let runtime = self.redacted().spec().as_container().container().runtime();
        let uses_host_mounts = !runtime.host_mounts().is_empty();
        if self.unredacted().spec().as_container().uses_host_mounts() != uses_host_mounts
            || !d.distinct()
        {
            return false;
        }
        let (mut secrets, mut plain, mut assets, mut addresses, mut volumes) = (0, 0, 0, 0, 0);
        let held = (
            d.secrets().len(),
            d.plain_values().len(),
            d.assets().len(),
            d.addresses().len(),
            d.volumes().len(),
        );
        for (_, env) in runtime.env_vars() {
            let valid = match env {
                SecretEnv(v) => take(v.secret_index(), &mut secrets, held.0),
                PlainValueEnv(v) => take(v.plain_value_index(), &mut plain, held.1),
                AssetEnv(v) => take(v.asset_index(), &mut assets, held.2),
                AddressEnv(v) => take(v.address_index(), &mut addresses, held.3),
                LiteralEnv(_) | OwnAddressEnv(_) => true,
            };
            if !valid {
                return false;
            }
        }
        runtime
            .cross_deployment_mounts()
            .all(|m| take(m.volume_index(), &mut volumes, held.4))
            && runtime
                .asset_mounts()
                .all(|m| take(m.asset_index(), &mut assets, held.2))
            && secrets == held.0
            && plain == held.1
            && assets == held.2
            && addresses == held.3
            && volumes == held.4
    }
}

impl block::MutationView<&[u8]> {
    pub fn owned_header(&self) -> crate::block::MutationHeader {
        Record::decode(self.nested(0)).expect("validated record")
    }
}
