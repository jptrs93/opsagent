//! Fields are written in tag order. Ordinary fields omit the zero value.
//! Presence is significant for options and for the selected arm of a union.
use crate::{
    block, control,
    entities::{core, reported},
    materialised,
};
use codec::{self, Malformed, Reader};
use std::collections::BTreeMap;

pub trait Record: Sized {
    fn encode(&self, out: &mut Vec<u8>);
    fn decode(bytes: &[u8]) -> Result<Self, Malformed>;

    fn encoded(&self) -> Vec<u8> {
        let mut out = Vec::new();
        self.encode(&mut out);
        out
    }
}

#[derive(Debug, Clone, Copy)]
enum Position {
    Field(u32),
    Present(u32),
    Item,
}

use Position::*;

impl Position {
    fn write_number(self, out: &mut Vec<u8>, n: u64) {
        match self {
            Field(_) if n == 0 => {}
            Field(tag) | Present(tag) => codec::put_varint_field(out, tag, n),
            Item => codec::put_varint(out, n),
        }
    }

    fn number(self, r: &mut Reader<'_>) -> Result<u64, Malformed> {
        match self {
            Field(tag) => codec::nonzero(r.varint_field(tag)?),
            Present(tag) => r.varint_field(tag)?.ok_or(Malformed),
            Item => r.varint(),
        }
    }

    fn write_bytes(self, out: &mut Vec<u8>, bytes: &[u8]) {
        match self {
            Field(_) if bytes.is_empty() => {}
            Field(tag) | Present(tag) => codec::put_len_field(out, tag, bytes),
            Item => codec::put_len_prefixed(out, bytes),
        }
    }

    fn bytes<'a>(self, r: &mut Reader<'a>) -> Result<&'a [u8], Malformed> {
        match self {
            Field(tag) => codec::nonempty(r.len_field(tag)?),
            Present(tag) => r.len_field(tag)?.ok_or(Malformed),
            Item => r.len_prefixed(),
        }
    }
}

trait Value: Sized {
    fn put(&self, pos: Position, out: &mut Vec<u8>);
    fn get(pos: Position, reader: &mut Reader<'_>) -> Result<Self, Malformed>;

    fn put_list(items: &[Self], out: &mut Vec<u8>) {
        for item in items {
            item.put(Item, out);
        }
    }

    fn list(bytes: &[u8]) -> Result<Vec<Self>, Malformed> {
        let mut items = Vec::new();
        let mut r = Reader::new(bytes);
        while !r.is_empty() {
            items.push(Self::get(Item, &mut r)?);
        }
        Ok(items)
    }
}

impl<T: Record> Value for T {
    fn put(&self, pos: Position, out: &mut Vec<u8>) {
        pos.write_bytes(out, &self.encoded());
    }
    fn get(pos: Position, r: &mut Reader<'_>) -> Result<Self, Malformed> {
        Self::decode(pos.bytes(r)?)
    }
}

impl<T: Value> Value for Option<T> {
    fn put(&self, pos: Position, out: &mut Vec<u8>) {
        match (pos, self) {
            (Field(tag) | Present(tag), Some(v)) => v.put(Present(tag), out),
            (Field(_), None) => {}
            (Present(tag), None) => codec::put_varint(out, u64::from(tag) << 3 | 3),
            (Item, Some(v)) => {
                out.push(1);
                v.put(Item, out);
            }
            (Item, None) => out.push(0),
        }
    }

    fn get(pos: Position, r: &mut Reader<'_>) -> Result<Self, Malformed> {
        match pos {
            Field(tag) if r.next_tag()? != Some(tag) => Ok(None),
            Present(tag) if r.clone().varint()? == u64::from(tag) << 3 | 3 => {
                r.varint()?;
                Ok(None)
            }
            Field(tag) | Present(tag) => T::get(Present(tag), r).map(Some),
            Item => codec::bool_of(r.varint()?)?
                .then(|| T::get(Item, r))
                .transpose(),
        }
    }
}

impl Value for f64 {
    fn put(&self, pos: Position, out: &mut Vec<u8>) {
        match pos {
            Field(_) if *self == 0.0 => return,
            Field(tag) | Present(tag) => codec::put_varint(out, u64::from(tag) << 3 | 1),
            Item => {}
        }
        out.extend_from_slice(&self.to_le_bytes());
    }
    fn get(pos: Position, r: &mut Reader<'_>) -> Result<Self, Malformed> {
        match pos {
            Field(tag) if !r.at_field(tag, 1)? => return Ok(0.0),
            Present(tag) if !r.at_field(tag, 1)? => return Err(Malformed),
            _ => {}
        }
        let v = Self::from_le_bytes(r.take(8)?.try_into().unwrap());
        if matches!(pos, Field(_)) && v == 0.0 {
            return Err(Malformed);
        }
        Ok(v)
    }
}

impl<T: Record> Record for std::sync::Arc<T> {
    fn encode(&self, out: &mut Vec<u8>) {
        self.as_ref().encode(out);
    }
    fn decode(bytes: &[u8]) -> Result<Self, Malformed> {
        T::decode(bytes).map(Self::new)
    }
}

impl<T: Record> Record for Box<T> {
    fn encode(&self, out: &mut Vec<u8>) {
        self.as_ref().encode(out);
    }
    fn decode(bytes: &[u8]) -> Result<Self, Malformed> {
        T::decode(bytes).map(Box::new)
    }
}

impl<T: Value> Record for Vec<T> {
    fn encode(&self, out: &mut Vec<u8>) {
        T::put_list(self, out);
    }
    fn decode(bytes: &[u8]) -> Result<Self, Malformed> {
        T::list(bytes)
    }
}

impl<K: Value + Ord, V: Value> Record for BTreeMap<K, V> {
    fn encode(&self, out: &mut Vec<u8>) {
        for (key, value) in self {
            key.put(Item, out);
            value.put(Item, out);
        }
    }
    fn decode(bytes: &[u8]) -> Result<Self, Malformed> {
        let mut r = Reader::new(bytes);
        let mut map = BTreeMap::new();
        while !r.is_empty() {
            let key = K::get(Item, &mut r)?;
            if map.last_key_value().is_some_and(|(last, _)| last >= &key) {
                return Err(Malformed);
            }
            map.insert(key, V::get(Item, &mut r)?);
        }
        Ok(map)
    }
}

impl Value for String {
    fn put(&self, pos: Position, out: &mut Vec<u8>) {
        pos.write_bytes(out, self.as_bytes());
    }
    fn get(pos: Position, r: &mut Reader<'_>) -> Result<Self, Malformed> {
        String::from_utf8(pos.bytes(r)?.to_vec()).map_err(|_| Malformed)
    }
}

impl<const N: usize> Value for [u8; N] {
    fn put(&self, pos: Position, out: &mut Vec<u8>) {
        if !matches!(pos, Field(_)) || self != &[0; N] {
            pos.write_bytes(out, self);
        }
    }
    fn get(pos: Position, r: &mut Reader<'_>) -> Result<Self, Malformed> {
        if let Field(tag) = pos {
            return codec::nonzero_array(r.len_field(tag)?);
        }
        pos.bytes(r)?.try_into().map_err(|_| Malformed)
    }
}

impl Value for u8 {
    fn put(&self, pos: Position, out: &mut Vec<u8>) {
        pos.write_number(out, u64::from(*self));
    }
    fn get(pos: Position, r: &mut Reader<'_>) -> Result<Self, Malformed> {
        codec::u8_of(pos.number(r)?)
    }
    fn put_list(items: &[Self], out: &mut Vec<u8>) {
        out.extend_from_slice(items);
    }
    fn list(bytes: &[u8]) -> Result<Vec<Self>, Malformed> {
        Ok(bytes.to_vec())
    }
}

macro_rules! number {
    ($ty:ty, $to:expr, $from:expr) => {
        impl Value for $ty {
            fn put(&self, pos: Position, out: &mut Vec<u8>) {
                pos.write_number(out, ($to)(*self));
            }
            fn get(pos: Position, r: &mut Reader<'_>) -> Result<Self, Malformed> {
                ($from)(pos.number(r)?)
            }
        }
    };
}
impl Value for u64 {
    fn put(&self, pos: Position, out: &mut Vec<u8>) {
        pos.write_number(out, *self);
    }
    fn get(pos: Position, r: &mut Reader<'_>) -> Result<Self, Malformed> {
        pos.number(r)
    }
}
number!(u32, u64::from, codec::u32_of);
number!(bool, u64::from, codec::bool_of);
number!(i64, codec::zigzag, |n| Ok(codec::unzigzag(n)));
number!(i32, |n: i32| codec::zigzag(n.into()), |n| i32::try_from(
    codec::unzigzag(n)
)
.map_err(|_| Malformed));

macro_rules! scalar {
    ($ty:ty) => {
        impl Value for $ty {
            fn put(&self, pos: Position, out: &mut Vec<u8>) {
                self.0.put(pos, out);
            }
            fn get(pos: Position, r: &mut Reader<'_>) -> Result<Self, Malformed> {
                Ok(Self(Value::get(pos, r)?))
            }
        }
        #[cfg(test)]
        impl sample::Sample for $ty {
            fn sample(s: &mut sample::Source) -> Self {
                Self(sample::Sample::sample(s))
            }
        }
    };
}

macro_rules! enumeration {
    ($ty:ty, $($name:ident),+) => {
        impl Value for $ty {
            fn put(&self, pos: Position, out: &mut Vec<u8>) { pos.write_number(out, *self as u64); }
            fn get(pos: Position, r: &mut Reader<'_>) -> Result<Self, Malformed> {
                let n = pos.number(r)?;
                $(if n == Self::$name as u64 { return Ok(Self::$name); })+
                Err(Malformed)
            }
        }
        #[cfg(test)]
        impl sample::Sample for $ty {
            fn sample(s: &mut sample::Source) -> Self {
                let all = [$(Self::$name),+];
                all[s.below(all.len())]
            }
        }
    }
}

macro_rules! record {
    ($ty:ty, $($field:ident: $tag:literal),*) => {
        impl Record for $ty {
            fn encode(&self, _out: &mut Vec<u8>) {
                $(self.$field.put(Field($tag), _out);)*
            }
            #[allow(unused_mut)]
            fn decode(bytes: &[u8]) -> Result<Self, Malformed> {
                let mut r = Reader::new(bytes);
                let value = Self { $($field: Value::get(Field($tag), &mut r)?),* };
                r.finish()?;
                Ok(value)
            }
        }
        #[cfg(test)]
        impl sample::Sample for $ty {
            fn sample(_s: &mut sample::Source) -> Self {
                Self { $($field: sample::Sample::sample(_s)),* }
            }
        }
    }
}

macro_rules! union {
    ($ty:ty, $($variant:ident: $tag:literal),+) => {
        impl Record for $ty {
            fn encode(&self, out: &mut Vec<u8>) {
                match self { $(Self::$variant(value) => value.put(Present($tag), out)),+ }
            }
            fn decode(bytes: &[u8]) -> Result<Self, Malformed> {
                let mut r = Reader::new(bytes);
                let value = match r.next_tag()? {
                    $(Some($tag) => Self::$variant(Value::get(Present($tag), &mut r)?),)+
                    _ => return Err(Malformed),
                };
                r.finish()?;
                Ok(value)
            }
        }
        #[cfg(test)]
        impl sample::Sample for $ty {
            fn sample(s: &mut sample::Source) -> Self {
                let arms: &[fn(&mut sample::Source) -> Self] =
                    &[$(|s| Self::$variant(sample::Sample::sample(s))),+];
                arms[s.below(arms.len())](s)
            }
        }
    }
}

mod authority;
mod entities;
mod external;
mod fields;
mod frames;
#[path = "partitions.rs"]
pub mod partitions;
#[cfg(test)]
pub(crate) mod sample;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scalar_defaults_are_omitted_and_options_preserve_presence() {
        let space = core::Space {
            id: core::SpaceNumber(0),
            name: core::Label("sys".into()),
        };
        let bytes = space.encoded();
        assert_eq!(bytes, [18, 3, b's', b'y', b's']);
        assert_eq!(core::Space::decode(&bytes), Ok(space));
        for invalid in [
            &[8, 0][..],
            &[8, 1, 8, 2],
            &[24, 1],
            &[18, 1, 255],
            &[18, 1, 97, 8, 1],
            &[18, 0],
        ] {
            assert_eq!(core::Space::decode(invalid), Err(Malformed));
        }
        let status = reported::NodeObservedStatus::from(
            crate::entities::reported::LogicalNodeObservedStatus {
                node_id: 1,
                updated_at: -1,
                is_connected: false,
                last_connected_at: Some(0),
                remote_address: String::new(),
            },
        );
        assert_eq!(
            reported::NodeObservedStatus::decode(&status.encoded()),
            Ok(status)
        );
    }

    #[test]
    fn a_union_requires_one_known_arm_even_for_a_default_value() {
        let setting = core::BoolSetting {
            value: core::BoolSettingValue::Bool(false),
        };
        assert_eq!(core::BoolSetting::decode(&setting.encoded()), Ok(setting));
        for invalid in [&[][..], &[8, 2], &[24, 1], &[8, 1, 18, 0]] {
            assert_eq!(core::BoolSettingValue::decode(invalid), Err(Malformed));
        }
    }
}

#[path = "views.rs"]
pub mod views;
