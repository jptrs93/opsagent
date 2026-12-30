//! `NodeReportedStatus.runtime_versions` held the line the reconciler made
//! of the container runtimes of the machine, `containerd 2.3.7, runc 1.5.3`
//! with a runtime that is not installed left out. It holds a record with
//! the version of each. A machine of no runtime holds no field in both
//! forms.
use super::{Leaf, Step};
use datamodel::{
    Record,
    entities::{core::SoftwareVersion, reported::RuntimeVersions},
    operations::EntityType,
};

pub(super) const STEP: Step = Step {
    name: "node-status-runtime-versions",
    entity_type: EntityType::NodeReportedStatus as u32,
    path: &[2, 6],
    leaf,
    unknown: None,
    names_absent: false,
    unique: None,
};

const FORM: &str = "not the line of the versions of containerd and runc";

fn version(text: &str) -> Result<Option<SoftwareVersion>, &'static str> {
    let form = text.len() <= 64
        && text.starts_with(|c: char| c.is_ascii_alphanumeric())
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"+._:~-".contains(&b));
    if form {
        Ok(Some(SoftwareVersion(text.into())))
    } else {
        Err("a version outside the form of a software version")
    }
}

fn leaf(bytes: &[u8]) -> Leaf {
    let line = std::str::from_utf8(bytes).map_err(|_| FORM)?;
    let mut new = RuntimeVersions::default();
    let mut parts = line.split(", ").peekable();
    if let Some(found) = parts.next_if(|part| part.starts_with("containerd ")) {
        new.containerd = version(&found["containerd ".len()..])?;
    }
    if let Some(found) = parts.next_if(|part| part.starts_with("runc ")) {
        new.runc = version(&found["runc ".len()..])?;
    }
    if parts.next().is_some() || new == RuntimeVersions::default() {
        return Err(FORM);
    }
    Ok(Some(new.encoded()))
}
