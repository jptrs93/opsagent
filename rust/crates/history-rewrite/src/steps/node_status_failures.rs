//! `NodeReportedStatus.failures` held a list of a part and the text of its
//! reason. It holds a record with one value for each part that failed. The
//! two texts the reconciler stated of the proxy have a value of their own,
//! and every other text is Unknown. A status of no failure holds no field
//! in both forms.
use super::{Leaf, Step};
use datamodel::{
    Record,
    codec::Reader,
    entities::reported::{
        DependenciesFailure, ProfileSshFailure, ProfileSudoFailure, ProxyFailure,
        ReconcileFailures, ReleaseFailure,
    },
    operations::EntityType,
};

pub(super) const STEP: Step = Step {
    name: "node-status-failures",
    entity_type: EntityType::NodeReportedStatus as u32,
    path: &[2, 4],
    leaf,
    unknown: Some(unknown),
    names_absent: false,
    unique: None,
};

const FORM: &str = "not a list of failures of a part and a text";

fn proxy(text: &[u8]) -> ProxyFailure {
    match text {
        b"the proxy crashed" => ProxyFailure::Crashed,
        b"the image of the proxy could not be prepared" => ProxyFailure::ImageFailed,
        _ => ProxyFailure::Unknown,
    }
}

/// The part and the text of each failure of the old list.
fn list(bytes: &[u8]) -> Result<Vec<(u64, &[u8])>, &'static str> {
    let mut failures = vec![];
    let mut reader = Reader::new(bytes);
    while !reader.is_empty() {
        let mut item = Reader::new(reader.len_prefixed().map_err(|_| FORM)?);
        let part = item.varint_field(1).map_err(|_| FORM)?.ok_or(FORM)?;
        let text = item.len_field(2).map_err(|_| FORM)?.unwrap_or_default();
        item.finish().map_err(|_| FORM)?;
        failures.push((part, text));
    }
    Ok(failures)
}

fn leaf(bytes: &[u8]) -> Leaf {
    let mut new = ReconcileFailures::default();
    for (part, text) in list(bytes)? {
        let free = match part {
            1 => new.release.replace(ReleaseFailure::Unknown).is_none(),
            2 => new.proxy.replace(proxy(text)).is_none(),
            3 => new
                .profile_ssh
                .replace(ProfileSshFailure::Unknown)
                .is_none(),
            4 => new
                .profile_sudo
                .replace(ProfileSudoFailure::Unknown)
                .is_none(),
            5 => new
                .dependencies
                .replace(DependenciesFailure::Unknown)
                .is_none(),
            _ => return Err("a failure of no part of a node"),
        };
        if !free {
            return Err("two failures of one part");
        }
    }
    Ok(Some(new.encoded()))
}

fn unknown(bytes: &[u8]) -> bool {
    list(bytes).is_ok_and(|failures| {
        failures
            .iter()
            .any(|&(part, text)| part != 2 || proxy(text) == ProxyFailure::Unknown)
    })
}
