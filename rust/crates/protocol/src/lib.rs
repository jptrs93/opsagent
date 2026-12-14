//! The external connection contract. Private application requests never enter this catalog.
pub mod framing;
pub use datamodel::protocols::{self as payload, messages as msg};
use datamodel::{
    Record,
    codec::{self, Malformed, Reader},
    operation_id::{client, cluster},
};
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct ExchangeId(pub u64);

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum Peer {
    Client,
    Server,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Malformed,
    UnknownOperation,
    UnexpectedMessage,
    WrongInitiator,
}

impl From<Malformed> for Error {
    fn from(_: Malformed) -> Self {
        Self::Malformed
    }
}

macro_rules! catalog {
    ($($op:ident = $partition:ident::$id:ident {
        $($from:ident $role:ident $variant:ident => $to:ident,)+
    })*) => {
        #[derive(Clone, Debug, PartialEq)]
        pub enum Message {
            $($op(msg::$op),)*
        }

        $(impl From<msg::$op> for Message {
            fn from(value: msg::$op) -> Self { Self::$op(value) }
        }
        impl TryFrom<Message> for msg::$op {
            type Error = Error;
            fn try_from(message: Message) -> Result<Self, Error> {
                if let Message::$op(value) = message { Ok(value) }
                else { Err(Error::UnexpectedMessage) }
            }
        })*

        impl Message {
            pub fn operation_id(&self) -> u32 {
                match self { $(Self::$op(_) => $partition::$id,)* }
            }
            pub(super) fn encode(&self, bytes: &mut Vec<u8>) {
                match self { $(Self::$op(v) => v.encode(bytes),)* }
            }
            pub(super) fn decode(operation: u32, bytes: &[u8]) -> Result<Self, Error> {
                match operation {
                    $($partition::$id => Ok(Self::$op(msg::$op::decode(bytes)?)),)*
                    _ => Err(Error::UnknownOperation)
                }
            }
            pub(super) fn transition(&self, state: &str, sender: Peer) -> Result<&'static str, Error> {
                match self {
                    $(Self::$op(v) => match (state, sender, v) {
                        $((stringify!($from), Peer::$role, msg::$op::$variant(_)) => Ok(stringify!($to)),)+
                        _ => Err(Error::UnexpectedMessage)
                    },)*
                }
            }
        }
    }
}
mod catalog;
pub use catalog::Message;

#[derive(Debug, Clone, PartialEq)]
pub struct Frame {
    pub id: ExchangeId,
    pub message: Message,
}

impl Frame {
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::new();
        codec::put_varint(&mut out, self.id.0);
        codec::put_varint(&mut out, self.message.operation_id().into());
        let mut body = Vec::new();
        self.message.encode(&mut body);
        codec::put_len_prefixed(&mut out, &body);
        out
    }
    pub fn decode(bytes: &[u8]) -> Result<Self, Error> {
        let mut r = Reader::new(bytes);
        let id = ExchangeId(r.varint()?);
        let operation = codec::u32_of(r.varint()?)?;
        let body = r.len_prefixed()?;
        r.finish()?;
        Ok(Self {
            id,
            message: Message::decode(operation, body)?,
        })
    }
}

/// One per tunnel. Odd numbers belong to client openings, even to server openings.
#[derive(Default, Debug)]
pub struct Exchanges {
    live: HashMap<ExchangeId, (u32, &'static str)>,
}

impl Exchanges {
    pub fn operation(&self, id: ExchangeId) -> Option<u32> {
        self.live.get(&id).map(|v| v.0)
    }

    /// Check before accepting or emitting a frame. A refusal ends only that exchange.
    pub fn advance(&mut self, sender: Peer, frame: &Frame) -> Result<(), Error> {
        let id = frame.id;
        let operation = frame.message.operation_id();
        let state = match self.live.get(&id) {
            Some((op, state)) if *op == operation => *state,
            Some(_) => return Err(Error::UnexpectedMessage),
            None => {
                if (id.0 % 2 == 1) != (sender == Peer::Client) {
                    return Err(Error::WrongInitiator);
                }
                "start"
            }
        };
        let next = frame.message.transition(state, sender)?;
        if next == "end" {
            self.live.remove(&id);
        } else {
            self.live.insert(id, (operation, next));
        }
        Ok(())
    }
}

impl Exchanges {
    /// Stop can only be sent after the subscription's opening response.
    pub fn stop(&self, id: ExchangeId) -> Option<Message> {
        let &(op, "Following") = self.live.get(&id)? else {
            return None;
        };
        let empty = payload::Empty {};
        match op {
            client::SUBSCRIBE => Some(msg::Subscribe::Stop(empty).into()),
            client::SUBSCRIBE_STATE => Some(msg::SubscribeState::Stop(empty).into()),
            cluster::FOLLOW_PROJECTION => Some(msg::FollowProjection::Stop(empty).into()),
            _ => None,
        }
    }
}
