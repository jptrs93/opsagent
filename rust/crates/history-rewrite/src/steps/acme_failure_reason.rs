//! `AcmeIssuanceAttempt.failure.reason` held a text. It holds a value of
//! `AcmeFailureReason`. The texts the primary and the node stated whole
//! have a value of their own, and every other text, such as the error of a
//! CA, is Unknown. A leaf does not change the kind of a field, so the step
//! writes the failure record.
use super::{Leaf, Step};
use datamodel::{
    Record,
    codec::{Reader, unzigzag},
    entities::core::{AcmeFailureReason, AcmeIssuanceFailure},
    operations::EntityType,
};

pub(super) const STEP: Step = Step {
    name: "acme-failure-reason",
    entity_type: EntityType::AcmeIssuanceAttempt as u32,
    path: &[10],
    leaf,
    unknown: Some(unknown),
    names_absent: false,
    unique: None,
};

const FORM: &str = "not a failure with the text of its reason";

fn reason(text: &[u8]) -> AcmeFailureReason {
    use AcmeFailureReason::*;
    match text {
        b"no route claims the hostname" => HostnameUnclaimed,
        b"the challenge method or publisher changed"
        | b"the routes of the hostname state another method" => PublisherChanged,
        b"the attempt passed its deadline" => DeadlineExceeded,
        b"the initiator disconnected" => InitiatorDisconnected,
        b"the initiator holds no order for this attempt" => OrderLost,
        _ => Unknown,
    }
}

/// The text of the reason and the time of the next attempt.
fn failure(bytes: &[u8]) -> Result<(&[u8], i64), &'static str> {
    let mut reader = Reader::new(bytes);
    let text = reader.len_field(1).map_err(|_| FORM)?.ok_or(FORM)?;
    let retry_after = reader.varint_field(2).map_err(|_| FORM)?.unwrap_or(0);
    reader.finish().map_err(|_| FORM)?;
    Ok((text, unzigzag(retry_after)))
}

fn leaf(bytes: &[u8]) -> Leaf {
    let (text, retry_after) = failure(bytes)?;
    let new = AcmeIssuanceFailure {
        reason: reason(text),
        retry_after,
    };
    Ok(Some(new.encoded()))
}

fn unknown(bytes: &[u8]) -> bool {
    failure(bytes).is_ok_and(|(text, _)| reason(text) == AcmeFailureReason::Unknown)
}
