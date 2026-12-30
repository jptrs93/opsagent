//! The external connection contract. Private application requests never enter this catalog.
pub mod framing;
pub use datamodel::protocols::{self as payload, messages as msg};
use datamodel::{
    Record,
    codec::{self, Malformed, Reader},
    operation_id::{client, cluster},
    views::Buffer,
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
    ($($op:ident = $partition:ident::$id:ident [$($arm:ident = $tag:literal),+] {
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
            pub fn tag(&self) -> u32 {
                match self { $(Self::$op(v) => match v { $(msg::$op::$arm(_) => $tag,)+ },)* }
            }
        }

        /// The tag of each arm of a message, by operation.
        #[allow(non_snake_case, non_upper_case_globals)]
        pub mod tag {
            $(pub mod $op { $(pub const $arm: u32 = $tag;)+ })*
        }

        pub(super) fn transition(header: Header, state: &str, sender: Peer) -> Result<&'static str, Error> {
            match header.operation {
                $($partition::$id => match (state, sender, header.tag) {
                    $((stringify!($from), Peer::$role, tag::$op::$variant) => Ok(stringify!($to)),)+
                    _ => Err(Error::UnexpectedMessage)
                },)*
                _ => Err(Error::UnknownOperation)
            }
        }
    }
}
mod catalog;
pub use catalog::{Message, Received, tag};
pub use datamodel::views::messages as view;

#[derive(Debug, Clone, PartialEq)]
pub struct Frame {
    pub id: ExchangeId,
    pub message: Message,
}

/// The message of a peer, sent on as the bytes that its validation read.
#[derive(Debug, Clone)]
pub struct Forwarded {
    pub header: Header,
    pub value: Buffer,
}

/// What a tunnel sends.
#[derive(Debug, Clone)]
pub enum Sent {
    Frame(Frame),
    Forwarded(Forwarded),
}

impl From<Frame> for Sent {
    fn from(frame: Frame) -> Self {
        Self::Frame(frame)
    }
}

impl Sent {
    pub fn header(&self) -> Header {
        match self {
            Self::Frame(frame) => frame.header(),
            Self::Forwarded(v) => v.header,
        }
    }

    pub fn encode(&self) -> Vec<u8> {
        let Forwarded { header, value } = match self {
            Self::Frame(frame) => return frame.encode(),
            Self::Forwarded(v) => v,
        };
        let value = value.as_ref();
        let body = codec::len_field_len(header.tag, value.len());
        let mut out = Vec::with_capacity(body + 30);
        codec::put_varint(&mut out, header.id.0);
        codec::put_varint(&mut out, header.operation.into());
        codec::put_varint(&mut out, body as u64);
        codec::put_len_field(&mut out, header.tag, value);
        out
    }
}

/// The front of a frame. The exchange graph reads nothing else of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Header {
    pub id: ExchangeId,
    pub operation: u32,
    pub tag: u32,
}

impl Header {
    pub fn decode(self, body: &[u8]) -> Result<Frame, Error> {
        Ok(Frame {
            id: self.id,
            message: Message::decode(self.operation, body)?,
        })
    }
}

impl Frame {
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::new();
        codec::put_varint(&mut out, self.id.0);
        codec::put_varint(&mut out, self.message.operation_id().into());
        let mut body = Vec::new();
        self.message.encode(&mut body);
        debug_assert_eq!(Reader::new(&body).next_tag(), Ok(Some(self.message.tag())));
        codec::put_len_prefixed(&mut out, &body);
        out
    }
    pub fn decode(bytes: &[u8]) -> Result<Self, Error> {
        let (id, operation, body) = Self::parts(bytes)?;
        Ok(Self {
            id,
            message: Message::decode(operation, body)?,
        })
    }

    pub fn header(&self) -> Header {
        Header {
            id: self.id,
            operation: self.message.operation_id(),
            tag: self.message.tag(),
        }
    }

    /// The header and the message as it was sent. The message is not decoded.
    pub fn split(bytes: &[u8]) -> Result<(Header, &[u8]), Error> {
        let (id, operation, body) = Self::parts(bytes)?;
        let tag = Reader::new(body).next_tag()?.ok_or(Malformed)?;
        let header = Header { id, operation, tag };
        Ok((header, body))
    }

    fn parts(bytes: &[u8]) -> Result<(ExchangeId, u32, &[u8]), Error> {
        let mut r = Reader::new(bytes);
        let id = ExchangeId(r.varint()?);
        let operation = codec::u32_of(r.varint()?)?;
        let body = r.len_prefixed()?;
        r.finish()?;
        Ok((id, operation, body))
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
        self.admit(sender, frame.header())
    }

    /// The same check from the header, before the message of a peer is decoded.
    pub fn admit(&mut self, sender: Peer, header: Header) -> Result<(), Error> {
        let Header { id, operation, .. } = header;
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
        let next = catalog::transition(header, state, sender)?;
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
            _ => None,
        }
    }
}
