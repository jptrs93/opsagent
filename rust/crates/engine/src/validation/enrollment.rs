use crate::Form;
use crate::{Error, Result, Rule};
use datamodel::entities::core::*;
use std::net::{Ipv4Addr, Ipv6Addr};

pub(crate) fn validate_enrollment(node: &Node) -> Result<()> {
    if node.unredacted.id != 0 {
        return Err(Error::Form(Form::Header));
    }
    visible_enrollment(&node.unredacted)
}

pub(crate) fn visible_enrollment(node: &datamodel::partitions::unredacted::Node) -> Result<()> {
    let report = &node.reported;
    if node.status != NodeLifecycleStatus::EnrollmentRequested
        || node.operator.name.0 != report.identifier
        || node.signing_public_key.0.len() != 32
        || node.capabilities.containers != Some(ContainerCapability { proxy: None })
        || node.operator.enrolled_time.is_some()
        || node.release.is_some()
        || node.profile.is_some()
        || report.architecture.is_none()
        || report.release.is_none()
        || report.capacity.is_none()
        || !canonical_key(&report.wg_public_key)
    {
        return Err(Error::Rule(Rule::NodeEnrollmentForm));
    }
    if let NodeReportedUnderlayAddress::IPv6Address(v) = &report.underlay_address
        && Ipv6Addr::from(v.octets).to_ipv4_mapped().is_some()
    {
        return Err(Error::Rule(Rule::NodeEnrollmentForm));
    }
    let mut previous = None;
    for address in &report.host_addresses {
        let text = match address {
            NodeReportedHostAddresses::IPv4Address(v) => Ipv4Addr::from(v.octets).to_string(),
            NodeReportedHostAddresses::IPv6Address(v) => {
                let addr = Ipv6Addr::from(v.octets);
                if addr.to_ipv4_mapped().is_some() {
                    return Err(Error::Rule(Rule::NodeEnrollmentForm));
                }
                addr.to_string()
            }
        };
        if previous.is_some_and(|p| p >= text) {
            return Err(Error::Rule(Rule::NodeEnrollmentForm));
        }
        previous = Some(text);
    }
    Ok(())
}

// Standard padded base64 for 32 bytes. The final digit has two zero pad bits.
fn canonical_key(key: &str) -> bool {
    let bytes = key.as_bytes();
    bytes.len() == 44
        && bytes[43] == b'='
        && b"AEIMQUYcgkosw048".contains(&bytes[42])
        && bytes[..42]
            .iter()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'+' | b'/'))
}
