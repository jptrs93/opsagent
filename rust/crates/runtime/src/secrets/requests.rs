//! The requests that the leader has open with each member. They share the
//! return queue of its connection with every other message, and a full
//! queue closes the connection.
use super::*;

/// The requests that a member may have to answer. A copy sends three
/// messages: the request, the receipt and the block of the copy.
pub(super) const PLACES: usize = crate::wire::RETURN_CAPACITY / 4;

/// A member that has not answered within this time is asked again.
pub(super) const TIMEOUT: i64 = 30_000;

/// What the leader asks a member for.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum Purpose {
    /// A key for the custodian of the leader.
    Transfer(u64),
    /// A key for another custodian, by the join ID of the transfer.
    Relay([u8; 32]),
    /// The copy of a key for the custody recipient.
    Copy(u64),
}

/// The deadline of each request that a member has yet to answer.
#[derive(Default, Debug)]
pub(crate) struct Requests(BTreeMap<(ConnectionId, Purpose), i64>);

impl Requests {
    pub(super) fn place(&self, member: ConnectionId) -> bool {
        self.0.keys().filter(|(m, _)| *m == member).count() < PLACES
    }

    /// False if the member has this request to answer already.
    pub(super) fn open(&mut self, member: ConnectionId, purpose: Purpose, now: i64) -> bool {
        let new = !self.0.contains_key(&(member, purpose));
        if new {
            self.0.insert((member, purpose), now + TIMEOUT);
        }
        new
    }

    pub(crate) fn close(&mut self, member: ConnectionId, purpose: Purpose) {
        self.0.remove(&(member, purpose));
    }

    /// Whether a member has a place again.
    pub(crate) fn expire(&mut self, now: i64) -> bool {
        let open = self.0.len();
        self.0.retain(|_, deadline| *deadline > now);
        self.0.len() != open
    }

    pub(super) fn deadline(&self) -> Option<i64> {
        self.0.values().copied().min()
    }
}

#[test]
fn requests_of_every_kind_share_the_places_of_a_member() {
    let member = |id| ConnectionId { application: 0, id };
    let mut requests = Requests::default();
    let kinds = [
        Purpose::Transfer(3),
        Purpose::Copy(3),
        Purpose::Relay([3; 32]),
    ];
    for purpose in kinds {
        assert!(requests.open(member(1), purpose, 0));
        assert!(!requests.open(member(1), purpose, 1));
    }
    for key in 4..PLACES as u64 {
        assert!(requests.place(member(1)));
        assert!(requests.open(member(1), Purpose::Copy(key), 1));
    }
    assert!(requests.place(member(1)));
    assert!(requests.open(member(1), Purpose::Transfer(4), 1));
    assert!(!requests.place(member(1)) && requests.place(member(2)));

    requests.close(member(1), Purpose::Transfer(3));
    assert!(requests.place(member(1)));
    assert!(requests.open(member(1), Purpose::Transfer(5), 1));
    assert!(!requests.place(member(1)));
    assert!(!requests.expire(TIMEOUT - 1));
    assert_eq!(requests.deadline(), Some(TIMEOUT));
    assert!(requests.expire(TIMEOUT));
    assert!(requests.place(member(1)));
}
