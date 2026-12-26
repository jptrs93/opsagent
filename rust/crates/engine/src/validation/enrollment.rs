use crate::Form;
use crate::{Error, Result, Rule};
use datamodel::entities::core::*;
use datamodel::views::{
    core::{NodeReportedHostAddressesView, NodeReportedUnderlayAddressView, NodeView},
    unredacted as visible,
};
use std::net::{Ipv4Addr, Ipv6Addr};

pub(crate) fn validate_enrollment(node: &Node) -> Result<()> {
    if node.unredacted.id != 0 {
        return Err(Error::Form(Form::Header));
    }
    visible_enrollment(&node.unredacted)
}

pub(crate) fn validate_enrollment_view(node: &NodeView) -> Result<()> {
    if node.unredacted().id() != 0 {
        return Err(Error::Form(Form::Header));
    }
    visible_enrollment_view(&node.unredacted())
}

pub(crate) fn visible_enrollment(node: &datamodel::partitions::unredacted::Node) -> Result<()> {
    let report = &node.reported;
    if node.status != NodeLifecycleStatus::EnrollmentRequested
        || node.operator.name.0 != node.signing_key.fingerprint()
        || !node.signing_key.well_formed()
        || node.capabilities.containers != Some(ContainerCapability { proxy: None })
        || node.operator.enrolled_time.is_some()
        || node.release.is_some()
        || node.profile.is_some()
        || report.architecture.is_none()
        || report.release.is_none()
        || report.capacity.is_none()
        || !reported_form(report)
    {
        return Err(Error::Rule(Rule::NodeEnrollmentForm));
    }
    Ok(())
}

fn visible_enrollment_view(node: &visible::NodeView<&[u8]>) -> Result<()> {
    let report = node.reported();
    if node.status() != NodeLifecycleStatus::EnrollmentRequested
        || node.operator().name() != datamodel::node::fingerprint(node.signing_key().as_bytes())
        || node.signing_key().public_key().len() != 32
        || node.capabilities().containers()
            != Some(datamodel::views::of(&ContainerCapability { proxy: None }).as_ref())
        || node.operator().enrolled_time().is_some()
        || node.release().is_some()
        || node.profile().is_some()
        || report.architecture().is_none()
        || report.release().is_none()
        || report.capacity().is_none()
        || !reported_form_view(&report)
    {
        return Err(Error::Rule(Rule::NodeEnrollmentForm));
    }
    Ok(())
}

pub(crate) fn reported_form(report: &datamodel::partitions::unredacted::NodeReported) -> bool {
    if let NodeReportedUnderlayAddress::IPv6Address(v) = &report.underlay_address
        && Ipv6Addr::from(v.octets).to_ipv4_mapped().is_some()
    {
        return false;
    }
    let mut previous = None;
    for address in &report.host_addresses {
        let text = match address {
            NodeReportedHostAddresses::IPv4Address(v) => Ipv4Addr::from(v.octets).to_string(),
            NodeReportedHostAddresses::IPv6Address(v) => {
                let addr = Ipv6Addr::from(v.octets);
                if addr.to_ipv4_mapped().is_some() {
                    return false;
                }
                addr.to_string()
            }
        };
        if previous.is_some_and(|p| p >= text) {
            return false;
        }
        previous = Some(text);
    }
    true
}

pub(crate) fn reported_form_view(report: &visible::NodeReportedView<&[u8]>) -> bool {
    if let NodeReportedUnderlayAddressView::IPv6Address(v) = report.underlay_address()
        && Ipv6Addr::from(v.octets()).to_ipv4_mapped().is_some()
    {
        return false;
    }
    let mut previous = None;
    for address in report.host_addresses() {
        let text = match address {
            NodeReportedHostAddressesView::IPv4Address(v) => Ipv4Addr::from(v.octets()).to_string(),
            NodeReportedHostAddressesView::IPv6Address(v) => {
                let addr = Ipv6Addr::from(v.octets());
                if addr.to_ipv4_mapped().is_some() {
                    return false;
                }
                addr.to_string()
            }
        };
        if previous.is_some_and(|p| p >= text) {
            return false;
        }
        previous = Some(text);
    }
    true
}
