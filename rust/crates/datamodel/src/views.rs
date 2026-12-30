//! Typed access to immutable canonical entity bytes. The owned root shares
//! its storage and indexes both partitions of a split entity. Deeper
//! records borrow from their parent and index only their own fields.
use super::{Field, Item, Position, Present, Record, Value};
use crate::{
    control as k,
    entities::{core as c, reported as r},
    partitions::{self, redacted as h, unredacted as u},
};
use bytes::Bytes;
use codec::{Malformed, Reader};
use std::{cell::Cell, collections::BTreeMap, marker::PhantomData, sync::Arc};

/// An entity, the value suffix of a materialised state element or a part
/// of the frame of a peer. Clones and parts share one allocation.
#[derive(Clone)]
pub struct Buffer(Bytes);

impl Buffer {
    pub fn suffix(bytes: Vec<u8>, len: usize) -> Self {
        let start = bytes.len() - len;
        Self(Bytes::from(bytes).slice(start..))
    }

    /// A part of this buffer, as a holder of the same allocation.
    pub fn part(&self, part: &[u8]) -> Self {
        Self(self.0.slice_ref(part))
    }
}

impl std::fmt::Debug for Buffer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Buffer({} bytes)", self.0.len())
    }
}

impl From<Vec<u8>> for Buffer {
    fn from(bytes: Vec<u8>) -> Self {
        Self(bytes.into())
    }
}

impl From<Bytes> for Buffer {
    fn from(bytes: Bytes) -> Self {
        Self(bytes)
    }
}

impl AsRef<[u8]> for Buffer {
    fn as_ref(&self) -> &[u8] {
        &self.0
    }
}

/// How a reader treats the bytes. A trusted read skips what it does not
/// return. A checked read validates every value and counts the items of
/// every list and map, so a caller can bound an owned record before it
/// builds one.
type Check<'c> = Option<&'c Cell<usize>>;

/// The type of the indexed view of a complete record.
pub trait ViewRecord: Record {
    type View: Clone;
    /// A shallow index of bytes that this process wrote or reads from its
    /// store. An accessor panics on bytes that are not canonical, so bytes
    /// of a peer go through the validation of the view.
    fn trusted(bytes: Buffer) -> Result<Self::View, Malformed>;
    fn check_structure(view: &Self::View) -> Result<(), Malformed>;
    /// Whether the bytes are a complete canonical value of the record.
    fn validate(bytes: &[u8]) -> Result<(), Malformed>;
    /// The view of bytes of a peer, with the items of its lists and maps.
    fn validated(bytes: Buffer) -> Result<(Self::View, usize), Malformed>;
}

#[derive(Clone)]
pub struct View<T, B, const N: usize, P = ()> {
    bytes: B,
    offsets: [usize; N],
    partitions: P,
    record: PhantomData<T>,
}

// A record of a peer can hold a credential, so the bytes are never printed.
impl<T, B: AsRef<[u8]>, const N: usize, P> std::fmt::Debug for View<T, B, N, P> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let name = std::any::type_name::<T>()
            .rsplit("::")
            .next()
            .unwrap_or_default();
        write!(f, "{name}({} bytes)", self.bytes.as_ref().len())
    }
}

impl<T: Record, B: AsRef<[u8]>, const N: usize, P: Copy> View<T, B, N, P> {
    pub fn as_bytes(&self) -> &[u8] {
        self.bytes.as_ref()
    }
    pub fn to_owned_record(&self) -> Result<T, Malformed> {
        T::decode(self.as_bytes())
    }
    pub fn as_ref(&self) -> View<T, &[u8], N, P> {
        View {
            bytes: self.as_bytes(),
            offsets: self.offsets,
            partitions: self.partitions,
            record: PhantomData,
        }
    }
}

impl<'a, T, const N: usize, P> View<T, &'a [u8], N, P> {
    /// The bytes for as long as their buffer, where `as_bytes` follows the view.
    pub fn bytes(&self) -> &'a [u8] {
        self.bytes
    }
}

impl<T: Clone, B: Copy, const N: usize, P: Copy> Copy for View<T, B, N, P> {}

// The encoding is canonical, so equal bytes are equal values.
impl<T, B: AsRef<[u8]>, C: AsRef<[u8]>, const N: usize, P> PartialEq<View<T, C, N, P>>
    for View<T, B, N, P>
{
    fn eq(&self, other: &View<T, C, N, P>) -> bool {
        self.bytes.as_ref() == other.bytes.as_ref()
    }
}

/// A record with no list and no map. Its owned form has a size that its
/// type fixes, apart from the strings and bytes it copies.
pub trait Flat {}

impl<T: Record + Flat, B: AsRef<[u8]>, const N: usize, P: Copy> View<T, B, N, P> {
    pub fn owned(&self) -> T {
        T::decode(self.as_bytes()).expect("validated record")
    }
}

/// Replacement fields are kept in canonical order. The original document
/// and any unmodified subtrees are never materialised as owned Rust values.
#[derive(Debug)]
pub struct Edit<T> {
    changes: BTreeMap<usize, Vec<u8>>,
    record: PhantomData<T>,
}

impl<T, B: AsRef<[u8]>, const N: usize, P: Copy> View<T, B, N, P>
where
    T: ViewRecord<View = View<T, Buffer, N, P>>,
{
    pub fn with(&self, edit: impl FnOnce(&mut Edit<T>)) -> Result<T::View, Malformed> {
        let mut e = Edit {
            changes: BTreeMap::new(),
            record: PhantomData,
        };
        edit(&mut e);
        let original = self.as_bytes();
        let mut out = Vec::with_capacity(original.len());
        let mut start = 0;
        for (i, replacement) in e.changes {
            out.extend_from_slice(&original[start..self.offsets[i]]);
            out.extend_from_slice(&replacement);
            start = self.offsets.get(i + 1).copied().unwrap_or(original.len());
        }
        out.extend_from_slice(&original[start..]);
        let replacement = T::trusted(out.into())?;
        T::check_structure(&replacement)?;
        Ok(replacement)
    }
}

/// Where an edit writes the value of a field.
#[derive(Debug)]
pub struct Slot<'a> {
    pos: Position,
    out: &'a mut Vec<u8>,
}

/// What an edit sets a field to: an owned value, or an encoding that a
/// view already holds.
pub trait Put<V> {
    fn put(self, slot: Slot<'_>);
}
#[allow(private_bounds)]
impl<V: Value> Put<V> for V {
    fn put(self, slot: Slot<'_>) {
        Value::put(&self, slot.pos, slot.out)
    }
}
impl<T: Record, B: AsRef<[u8]>, const N: usize, P: Copy> Put<T> for View<T, B, N, P> {
    fn put(self, slot: Slot<'_>) {
        slot.pos.write_bytes(slot.out, self.as_bytes())
    }
}
impl Put<String> for &str {
    fn put(self, slot: Slot<'_>) {
        slot.pos.write_bytes(slot.out, self.as_bytes())
    }
}
impl Put<Vec<u8>> for &[u8] {
    fn put(self, slot: Slot<'_>) {
        slot.pos.write_bytes(slot.out, self)
    }
}

/// The items of a list, encoded as they are produced.
#[derive(Debug)]
pub struct Listed<I>(pub I);
#[allow(private_bounds)]
impl<T: Value, I: Iterator<Item = T>> Put<Vec<T>> for Listed<I> {
    fn put(self, slot: Slot<'_>) {
        let mut body = Vec::new();
        for item in self.0 {
            Value::put(&item, Item, &mut body);
        }
        slot.pos.write_bytes(slot.out, &body)
    }
}

/// Lists joined in order, as the bytes that their views hold.
#[derive(Debug)]
pub struct Joined<I>(pub I);
impl<'a, T: 'a, I: Iterator<Item = Items<'a, T>>> Put<Vec<T>> for Joined<I> {
    fn put(self, slot: Slot<'_>) {
        let mut body = Vec::new();
        for list in self.0 {
            body.extend_from_slice(list.0.rest());
        }
        slot.pos.write_bytes(slot.out, &body)
    }
}

/// Skip a trusted field without descending into nested records or lists.
fn skip(reader: &mut Reader<'_>, tag: u32) -> Result<(), Malformed> {
    if reader.next_tag()? != Some(tag) {
        return Ok(());
    }
    match reader.varint()? & 7 {
        0 => {
            reader.varint()?;
        }
        1 => {
            reader.take(8)?;
        }
        2 => {
            reader.len_prefixed()?;
        }
        _ => return Err(Malformed),
    }
    Ok(())
}

/// Projection of the owned field type onto the lifetime of the backing bytes.
pub trait Borrowed {
    type Output<'a>;
}
trait Read: Borrowed {
    fn read<'a>(
        pos: Position,
        r: &mut Reader<'a>,
        check: Check<'_>,
    ) -> Result<Self::Output<'a>, Malformed>;

    fn skip_item(r: &mut Reader<'_>) {
        Self::read(Item, r, None).expect("validated list item");
    }
}

macro_rules! scalar_view {
    ($($ty:ty),+ $(,)?) => {$(
        impl Borrowed for $ty { type Output<'a> = Self; }
        impl Read for $ty {
            fn read<'a>(pos: Position, r: &mut Reader<'a>, _: Check<'_>) -> Result<Self, Malformed> {
                Value::get(pos, r)
            }
        }
    )+}
}
scalar_view!(bool, i32, i64, u8, u32, u64, f64);
impl<const N: usize> Borrowed for [u8; N] {
    type Output<'a> = Self;
}
impl<const N: usize> Read for [u8; N] {
    fn read<'a>(pos: Position, r: &mut Reader<'a>, _: Check<'_>) -> Result<Self, Malformed> {
        Value::get(pos, r)
    }
}
macro_rules! string_view {
    ($($ty:ty),+) => {$(
        impl Borrowed for $ty { type Output<'a> = &'a str; }
        impl Read for $ty {
            fn read<'a>(pos: Position, r: &mut Reader<'a>, _: Check<'_>) -> Result<&'a str, Malformed> {
                std::str::from_utf8(pos.bytes(r)?).map_err(|_| Malformed)
            }
        }
    )+}
}
string_view!(String);
macro_rules! bytes_view {
    ($($ty:ty),+) => {$(
        impl Borrowed for $ty { type Output<'a> = &'a [u8]; }
        impl Read for $ty {
            fn read<'a>(pos: Position, r: &mut Reader<'a>, _: Check<'_>) -> Result<&'a [u8], Malformed> {
                pos.bytes(r)
            }
        }
    )+}
}
bytes_view!(Vec<u8>);
macro_rules! pointer_view {
    ($($pointer:ident),+) => {$(
        impl<T: Borrowed> Borrowed for $pointer<T> {
            type Output<'a> = T::Output<'a>;
        }
        impl<T: Read> Read for $pointer<T> {
            fn read<'a>(
                pos: Position,
                r: &mut Reader<'a>,
                validate: Check<'_>,
            ) -> Result<Self::Output<'a>, Malformed> {
                T::read(pos, r, validate)
            }
        }
    )+};
}
pointer_view!(Box, Arc);
impl<T: Borrowed> Borrowed for Option<T> {
    type Output<'a> = Option<T::Output<'a>>;
}
impl<T: Read> Read for Option<T> {
    fn read<'a>(
        pos: Position,
        r: &mut Reader<'a>,
        validate: Check<'_>,
    ) -> Result<Self::Output<'a>, Malformed> {
        match pos {
            Field(tag) if r.next_tag()? != Some(tag) => Ok(None),
            Present(tag) if r.clone().varint()? == u64::from(tag) << 3 | 3 => {
                r.varint()?;
                Ok(None)
            }
            Field(tag) | Present(tag) => T::read(Present(tag), r, validate).map(Some),
            Item => codec::bool_of(r.varint()?)?
                .then(|| T::read(Item, r, validate))
                .transpose(),
        }
    }
}

#[derive(Debug)]
pub struct Items<'a, T>(Reader<'a>, PhantomData<T>);
impl<T> Clone for Items<'_, T> {
    fn clone(&self) -> Self {
        Items(self.0.clone(), PhantomData)
    }
}
impl<'a, T: Read> Iterator for Items<'a, T> {
    type Item = T::Output<'a>;
    fn next(&mut self) -> Option<Self::Item> {
        (!self.0.is_empty()).then(|| T::read(Item, &mut self.0, None).expect("validated list item"))
    }
    fn count(mut self) -> usize {
        let mut count = 0;
        while !self.0.is_empty() {
            T::skip_item(&mut self.0);
            count += 1;
        }
        count
    }
}
#[allow(private_bounds)]
impl<'a, T: Read> Items<'a, T> {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    pub fn len(&self) -> usize {
        self.iter().count()
    }
    pub fn iter(&self) -> Self {
        Items(self.0.clone(), PhantomData)
    }
    pub fn first(&self) -> Option<T::Output<'a>> {
        self.iter().next()
    }
    pub fn contains(&self, value: &T::Output<'a>) -> bool
    where
        T::Output<'a>: PartialEq,
    {
        self.iter().any(|v| v == *value)
    }
}
impl<'a, T: Read> IntoIterator for &Items<'a, T> {
    type Item = T::Output<'a>;
    type IntoIter = Items<'a, T>;
    fn into_iter(self) -> Items<'a, T> {
        self.iter()
    }
}
impl<T> PartialEq for Items<'_, T> {
    fn eq(&self, other: &Self) -> bool {
        self.0.clone().take(self.0.len()) == other.0.clone().take(other.0.len())
    }
}
macro_rules! list_view {
    ($ty:ty) => {
        impl Borrowed for Vec<$ty> {
            type Output<'a> = Items<'a, $ty>;
        }
        impl Read for Vec<$ty> {
            fn read<'a>(
                pos: Position,
                r: &mut Reader<'a>,
                validate: Check<'_>,
            ) -> Result<Self::Output<'a>, Malformed> {
                let items = Reader::new(pos.bytes(r)?);
                if let Some(count) = validate {
                    let mut check = items.clone();
                    while !check.is_empty() {
                        <$ty>::read(Item, &mut check, validate)?;
                        count.set(count.get() + 1);
                    }
                }
                Ok(Items(items, PhantomData))
            }
        }
    };
}
impl<K: Borrowed, V: Borrowed> Borrowed for (K, V) {
    type Output<'a> = (K::Output<'a>, V::Output<'a>);
}
impl<K: Read, V: Read> Read for (K, V) {
    fn read<'a>(
        _: Position,
        r: &mut Reader<'a>,
        check: Check<'_>,
    ) -> Result<Self::Output<'a>, Malformed> {
        Ok((K::read(Item, r, check)?, V::read(Item, r, check)?))
    }
}
impl<K: Borrowed, V: Borrowed> Borrowed for BTreeMap<K, V> {
    type Output<'a> = Items<'a, (K, V)>;
}
impl<K: Read, V: Read> Read for BTreeMap<K, V>
where
    for<'a> K::Output<'a>: Ord,
{
    fn read<'a>(
        pos: Position,
        r: &mut Reader<'a>,
        validate: Check<'_>,
    ) -> Result<Self::Output<'a>, Malformed> {
        let items = Reader::new(pos.bytes(r)?);
        if let Some(count) = validate {
            let mut check = items.clone();
            let mut last = None;
            while !check.is_empty() {
                let (key, _) = <(K, V)>::read(Item, &mut check, validate)?;
                if last.as_ref().is_some_and(|v| v >= &key) {
                    return Err(Malformed);
                }
                last = Some(key);
                count.set(count.get() + 1);
            }
        }
        Ok(Items(items, PhantomData))
    }
}

impl<T, const N: usize, P> View<T, Buffer, N, P> {
    pub(crate) fn buffer(&self) -> &Buffer {
        &self.bytes
    }

    pub fn into_bytes(self) -> Vec<u8> {
        self.bytes.0.into()
    }
    pub fn into_buffer(self) -> Buffer {
        self.bytes
    }
}

impl<T, const N: usize, P: Copy> View<T, &[u8], N, P> {
    /// The same view as a holder of the allocation that it borrows from.
    pub fn held(&self, buffer: &Buffer) -> View<T, Buffer, N, P> {
        View {
            bytes: buffer.part(self.bytes),
            offsets: self.offsets,
            partitions: self.partitions,
            record: PhantomData,
        }
    }
}

impl<'a, T, const N: usize, P: Copy> View<T, &'a [u8], N, P> {
    /// The bytes of the record in a field. An absent field has none.
    fn nested(&self, index: usize) -> &'a [u8] {
        let end = self
            .offsets
            .get(index + 1)
            .map_or(self.bytes.len(), |end| *end);
        let mut field = Reader::new(&self.bytes[self.offsets[index]..end]);
        if field.is_empty() {
            return &[];
        }
        field
            .varint()
            .and_then(|_| field.len_prefixed())
            .expect("validated field")
    }
}

macro_rules! view_methods {
    ($name:ident, $ty:ty, $check:expr, $( ($field:ident, $value:ty, $pos:ident($tag:literal), $index:literal), )*) => {
        impl ViewRecord for $ty {
            type View = $name;
            fn trusted(bytes: Buffer) -> Result<Self::View, Malformed> {
                $name::parse(bytes, None)
            }
            fn validated(bytes: Buffer) -> Result<(Self::View, usize), Malformed> {
                let count = Cell::new(0);
                Ok(($name::parse(bytes, Some(&count))?, count.get()))
            }
            fn check_structure(view: &Self::View) -> Result<(), Malformed> {
                view.check_shared()
            }
            fn validate(bytes: &[u8]) -> Result<(), Malformed> {
                $name::validate(bytes).map(drop)
            }
        }
        impl Borrowed for $ty { type Output<'a> = $name<&'a [u8]>; }
        impl Read for $ty {
            fn read<'a>(pos: Position, r: &mut Reader<'a>, validate: Check<'_>) -> Result<Self::Output<'a>, Malformed> {
                $name::<_>::parse(pos.bytes(r)?, validate)
            }
            fn skip_item(r: &mut Reader<'_>) {
                r.len_prefixed().expect("validated list item");
            }
        }
        impl $name {
            /// The trusted index over borrowed bytes.
            pub fn trusted_ref(bytes: &[u8]) -> Result<$name<&[u8]>, Malformed> {
                $name::<_>::parse(bytes, None)
            }
            /// Validate all fields, nested values and shared partition structure.
            pub fn validate(bytes: &[u8]) -> Result<$name<&[u8]>, Malformed> {
                $name::<_>::parse(bytes, Some(&Cell::new(0)))
            }
        }
        impl<B: AsRef<[u8]>> $name<B> {
            fn check_shared(&self) -> Result<(), Malformed> {
                ($check)(&self.as_ref())
            }
        }
        impl Edit<$ty> {
            $(
                pub fn $field(&mut self, value: impl Put<$value>) {
                    let out = self.changes.entry($index).or_default();
                    out.clear();
                    value.put(Slot { pos: $pos($tag), out });
                }
            )*
        }
    }
}

macro_rules! record_view {
    ($name:ident, $ty:ty, $count:literal, $check:expr, $( ($field:ident, $value:ty, $pos:ident($tag:literal), $index:literal), )*) => {
        pub type $name<B = Buffer> = View<$ty, B, $count>;
        view_methods!($name, $ty, $check, $( ($field, $value, $pos($tag), $index), )*);

        impl<B: AsRef<[u8]>> $name<B> {
            #[allow(unused_mut)]
            pub(super) fn parse(bytes: B, validate: Check<'_>) -> Result<Self, Malformed> {
                let b = bytes.as_ref();
                let mut reader = Reader::new(b);
                let mut offsets = [0; $count];
                $(
                    offsets[$index] = b.len() - reader.len();
                    if validate.is_some() {
                        <$value>::read($pos($tag), &mut reader, validate)?;
                    } else {
                        skip(&mut reader, $tag)?;
                    }
                )*
                reader.finish()?;
                let result = Self { bytes, offsets, partitions: (), record: PhantomData };
                if validate.is_some() {
                    result.check_shared()?;
                }
                Ok(result)
            }
        }
        impl<'a> $name<&'a [u8]> {
            $(
                pub fn $field(&self) -> <$value as Borrowed>::Output<'a> {
                    let bytes: &'a [u8] = self.bytes;
                    let mut reader = Reader::new(&bytes[self.offsets[$index]..]);
                    <$value>::read($pos($tag), &mut reader, None).expect("validated field")
                }
            )*
        }
        impl $name<Buffer> {
            $(
                pub fn $field(&self) -> <$value as Borrowed>::Output<'_> {
                    self.as_ref().$field()
                }
            )*
        }
    };
}

/// Offsets within each partition stay relative to its own payload. The
/// two outer field offsets still refer to their tags so an edit can
/// replace a whole partition, including its length prefix.
#[derive(Clone, Copy, Debug)]
pub struct Partitions<const R: usize, const U: usize> {
    redacted_start: usize,
    redacted: [usize; R],
    unredacted_start: usize,
    unredacted: [usize; U],
}

macro_rules! split_view {
    ($view:ident, $ty:ty, $check:expr, ($hidden:ty, $r:literal), ($visible:ty, $u:literal),) => {
        pub type $view<B = Buffer> = View<$ty, B, 2, Partitions<$r, $u>>;
        #[cfg(test)]
        impl crate::records::sample::Sample for $ty {
            fn sample(s: &mut crate::records::sample::Source) -> Self {
                Self {
                    redacted: crate::records::sample::Sample::sample(s),
                    unredacted: crate::records::sample::Sample::sample(s),
                }
            }
        }
        view_methods!(
            $view,
            $ty,
            $check,
            (redacted, $hidden, Present(2), 0),
            (unredacted, $visible, Present(3), 1),
        );

        impl<B: AsRef<[u8]>> $view<B> {
            fn parse(bytes: B, validate: Check<'_>) -> Result<Self, Malformed> {
                let b = bytes.as_ref();
                let mut reader = Reader::new(b);
                let hidden = Present(2).bytes(&mut reader)?;
                let boundary = b.len() - reader.len();
                let visible = Present(3).bytes(&mut reader)?;
                reader.finish()?;
                let partitions = Partitions {
                    redacted_start: boundary - hidden.len(),
                    redacted: View::<$hidden, _, $r>::parse(hidden, validate)?.offsets,
                    unredacted_start: b.len() - visible.len(),
                    unredacted: View::<$visible, _, $u>::parse(visible, validate)?.offsets,
                };
                let result = Self {
                    bytes,
                    offsets: [0, boundary],
                    partitions,
                    record: PhantomData,
                };
                if validate.is_some() {
                    result.check_shared()?;
                }
                Ok(result)
            }

            /// The items of every list and map of both partitions, at every depth.
            pub fn items(&self) -> usize {
                let count = Cell::new(0);
                $view::<&[u8]>::parse(self.as_bytes(), Some(&count)).expect("validated entity");
                count.get()
            }

            pub fn with_redacted(
                &self,
                edit: impl FnOnce(&mut Edit<$hidden>),
            ) -> Result<$view, Malformed> {
                let edited = self.as_ref().redacted().with(edit)?;
                self.with(|e| {
                    codec::put_len_field(e.changes.entry(0).or_default(), 2, edited.as_bytes())
                })
            }
            pub fn with_unredacted(
                &self,
                edit: impl FnOnce(&mut Edit<$visible>),
            ) -> Result<$view, Malformed> {
                let edited = self.as_ref().unredacted().with(edit)?;
                self.with(|e| {
                    codec::put_len_field(e.changes.entry(1).or_default(), 3, edited.as_bytes())
                })
            }
        }

        impl<'a> $view<&'a [u8]> {
            pub fn redacted(&self) -> View<$hidden, &'a [u8], $r> {
                let bytes: &'a [u8] = self.bytes;
                View {
                    bytes: &bytes[self.partitions.redacted_start..self.offsets[1]],
                    offsets: self.partitions.redacted,
                    partitions: (),
                    record: PhantomData,
                }
            }

            pub fn unredacted(&self) -> View<$visible, &'a [u8], $u> {
                let bytes: &'a [u8] = self.bytes;
                View {
                    bytes: &bytes[self.partitions.unredacted_start..],
                    offsets: self.partitions.unredacted,
                    partitions: (),
                    record: PhantomData,
                }
            }
        }

        impl $view<Buffer> {
            pub fn redacted(&self) -> View<$hidden, &[u8], $r> {
                self.as_ref().redacted()
            }

            pub fn unredacted(&self) -> View<$visible, &[u8], $u> {
                self.as_ref().unredacted()
            }
        }
    };
}

trait Materialise<T> {
    fn materialise(&self) -> Result<T, Malformed>;
}
impl<T: Record, B: AsRef<[u8]>, const N: usize, P: Copy> Materialise<T> for View<T, B, N, P> {
    fn materialise(&self) -> Result<T, Malformed> {
        self.to_owned_record()
    }
}
impl Materialise<String> for &str {
    fn materialise(&self) -> Result<String, Malformed> {
        Ok((*self).to_owned())
    }
}
impl Materialise<Vec<u8>> for &[u8] {
    fn materialise(&self) -> Result<Vec<u8>, Malformed> {
        Ok(self.to_vec())
    }
}
impl<T: Copy> Materialise<T> for T {
    fn materialise(&self) -> Result<T, Malformed> {
        Ok(*self)
    }
}

macro_rules! union_view {
    ($name:ident, $ty:ty, $(($variant:ident, $value:ty, $tag:literal),)+) => {
        #[derive(Debug, Clone, PartialEq)]
        pub enum $name<'a> {
            $($variant(<$value as Borrowed>::Output<'a>),)+
        }
        impl $name<'_> {
            pub fn to_owned_record(&self) -> Result<$ty, Malformed> {
                match self {
                    $(Self::$variant(child) => Ok(<$ty>::$variant(
                        Materialise::<$value>::materialise(child)?.into(),
                    )),)+
                }
            }
        }
        impl Put<$ty> for $name<'_> {
            fn put(self, slot: Slot<'_>) {
                let mut body = Vec::new();
                match self {
                    $(Self::$variant(child) => Put::<$value>::put(
                        child,
                        Slot { pos: Present($tag), out: &mut body },
                    ),)+
                }
                slot.pos.write_bytes(slot.out, &body)
            }
        }
        impl Borrowed for $ty { type Output<'a> = $name<'a>; }
        impl Read for $ty {
            fn read<'a>(pos: Position, r: &mut Reader<'a>, validate: Check<'_>) -> Result<Self::Output<'a>, Malformed> {
                let mut reader = Reader::new(pos.bytes(r)?);
                let value = match reader.next_tag()? {
                    $(Some($tag) => $name::$variant(<$value>::read(Present($tag), &mut reader, validate)?),)+
                    _ => return Err(Malformed),
                };
                reader.finish()?;
                Ok(value)
            }
        }
    }
}

/// The message of an operation as a peer sends it. An arm that only this
/// process sends has no view, so its tag is refused.
macro_rules! message_view {
    ($name:ident, $ty:ty, $(($variant:ident, $value:ty, $tag:literal),)+) => {
        #[derive(Clone)]
        pub enum $name<'a> {
            $($variant(<$value as Borrowed>::Output<'a>),)+
        }
        impl std::fmt::Debug for $name<'_> {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                match self { $(Self::$variant(_) => f.write_str(stringify!($variant)),)+ }
            }
        }
        #[cfg(test)]
        impl tests::Sent for $ty {
            const TAGS: &'static [u32] = &[$($tag),+];
            fn validate(bytes: &[u8]) -> Result<(), Malformed> {
                $name::validate(bytes).map(drop)
            }
        }
        impl<'a> $name<'a> {
            /// Validate the whole message, with every nested value.
            pub fn validate(bytes: &'a [u8]) -> Result<Self, Malformed> {
                let mut reader = Reader::new(bytes);
                let value = match reader.next_tag()? {
                    $(Some($tag) => Self::$variant(<$value>::read(
                        Present($tag),
                        &mut reader,
                        Some(&Cell::new(0)),
                    )?),)+
                    _ => return Err(Malformed),
                };
                reader.finish()?;
                Ok(value)
            }
        }
    }
}

#[path = "views/generated.rs"]
mod generated;
pub use generated::*;
#[path = "views/domain.rs"]
mod domain;
pub use domain::of;
#[path = "views/external.rs"]
mod external;
pub use external::*;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::records::sample::{Sample, Source};

    /// The message of an operation with the arms that a peer sends.
    pub(super) trait Sent: Record + Sample {
        const TAGS: &'static [u32];
        fn validate(bytes: &[u8]) -> Result<(), Malformed>;
    }

    pub(super) struct Agreement {
        pub types: usize,
    }

    impl Agreement {
        pub(super) fn record<T: ViewRecord + Sample>(&mut self) {
            self.check::<T>(|b| T::validate(b).is_ok(), |b| T::decode(b).is_ok());
        }

        pub(super) fn message<T: Sent>(&mut self) {
            let sent = |b: &[u8]| {
                Reader::new(b)
                    .next_tag()
                    .is_ok_and(|tag| tag.is_some_and(|tag| T::TAGS.contains(&tag)))
            };
            self.check::<T>(
                |b| T::validate(b).is_ok(),
                |b| sent(b) && T::decode(b).is_ok(),
            );
        }

        fn check<T: Record + Sample>(
            &mut self,
            view: impl Fn(&[u8]) -> bool,
            owned: impl Fn(&[u8]) -> bool,
        ) {
            let name = std::any::type_name::<T>();
            let compare = |b: &[u8]| {
                assert_eq!(view(b), owned(b), "{name} {b:?}");
                if view(b) {
                    assert_eq!(T::decode(b).unwrap().encoded(), b, "{name}");
                }
            };
            let mut source = Source::new(name);
            let mut accepted = 0;
            for _ in 0..400 {
                let mut bytes = T::sample(&mut source).encoded();
                compare(&bytes);
                if !view(&bytes) {
                    continue;
                }
                let step = bytes.len().div_ceil(192).max(1);
                for i in (0..bytes.len()).step_by(step) {
                    compare(&bytes[..i]);
                    let saved = bytes[i];
                    for byte in [0, 1, 3, 128, 255, saved.wrapping_add(1), saved ^ 8] {
                        bytes[i] = byte;
                        compare(&bytes);
                    }
                    bytes[i] = saved;
                }
                accepted += 1;
                if accepted == 5 {
                    break;
                }
            }
            assert!(accepted > 0, "{name} has no valid sample");
            self.types += 1;
        }
    }

    #[test]
    fn validation_accepts_what_the_owned_decoder_accepts_for_every_view() {
        let mut agreement = Agreement { types: 0 };
        generated::each_view(&mut agreement);
        external::each_view(&mut agreement);
        assert!(agreement.types > 450, "{}", agreement.types);
    }
}
