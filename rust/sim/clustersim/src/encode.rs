use datamodel::codec;

#[derive(Debug)]
pub(crate) struct Fields<'a> {
    out: &'a mut Vec<u8>,
    last: u32,
}

impl<'a> Fields<'a> {
    pub(crate) fn new(out: &'a mut Vec<u8>) -> Self {
        Self { out, last: 0 }
    }

    fn tag(&mut self, tag: u32) {
        assert!(tag > self.last, "fields in the order of their tags");
        self.last = tag;
    }

    pub(crate) fn uint(&mut self, tag: u32, value: u64) -> &mut Self {
        self.tag(tag);
        if value != 0 {
            codec::put_varint_field(self.out, tag, value);
        }
        self
    }

    pub(crate) fn some_uint(&mut self, tag: u32, value: Option<u64>) -> &mut Self {
        self.tag(tag);
        if let Some(value) = value {
            codec::put_varint_field(self.out, tag, value);
        }
        self
    }

    pub(crate) fn int(&mut self, tag: u32, value: i64) -> &mut Self {
        self.tag(tag);
        if value != 0 {
            codec::put_varint_field(self.out, tag, codec::zigzag(value));
        }
        self
    }

    pub(crate) fn some_int(&mut self, tag: u32, value: Option<i64>) -> &mut Self {
        self.tag(tag);
        if let Some(value) = value {
            codec::put_varint_field(self.out, tag, codec::zigzag(value));
        }
        self
    }

    pub(crate) fn flag(&mut self, tag: u32, value: bool) -> &mut Self {
        self.uint(tag, u64::from(value))
    }

    pub(crate) fn text(&mut self, tag: u32, value: &str) -> &mut Self {
        self.bytes(tag, value.as_bytes())
    }

    pub(crate) fn bytes(&mut self, tag: u32, value: &[u8]) -> &mut Self {
        self.tag(tag);
        if !value.is_empty() {
            codec::put_len_field(self.out, tag, value);
        }
        self
    }

    pub(crate) fn record(&mut self, tag: u32, write: impl FnOnce(&mut Fields<'_>)) -> &mut Self {
        self.tag(tag);
        let mut body = Vec::new();
        write(&mut Fields::new(&mut body));
        if !body.is_empty() {
            codec::put_len_field(self.out, tag, &body);
        }
        self
    }

    pub(crate) fn some_record<T>(
        &mut self,
        tag: u32,
        value: Option<&T>,
        write: impl FnOnce(&mut Fields<'_>, &T),
    ) -> &mut Self {
        self.tag(tag);
        if let Some(value) = value {
            let mut body = Vec::new();
            write(&mut Fields::new(&mut body), value);
            codec::put_len_field(self.out, tag, &body);
        }
        self
    }

    pub(crate) fn records<T>(
        &mut self,
        tag: u32,
        items: &[T],
        write: impl Fn(&mut Fields<'_>, &T),
    ) -> &mut Self {
        self.tag(tag);
        if !items.is_empty() {
            let mut list = Vec::new();
            for item in items {
                let mut body = Vec::new();
                write(&mut Fields::new(&mut body), item);
                codec::put_len_prefixed(&mut list, &body);
            }
            codec::put_len_field(self.out, tag, &list);
        }
        self
    }

    pub(crate) fn texts(&mut self, tag: u32, items: &[String]) -> &mut Self {
        self.tag(tag);
        if !items.is_empty() {
            let mut list = Vec::new();
            for item in items {
                codec::put_len_prefixed(&mut list, item.as_bytes());
            }
            codec::put_len_field(self.out, tag, &list);
        }
        self
    }

    pub(crate) fn uints(&mut self, tag: u32, items: &[u64]) -> &mut Self {
        self.tag(tag);
        if !items.is_empty() {
            let mut list = Vec::new();
            for item in items {
                codec::put_varint(&mut list, *item);
            }
            codec::put_len_field(self.out, tag, &list);
        }
        self
    }

    pub(crate) fn choice(
        &mut self,
        tag: u32,
        alternative: u32,
        write: impl FnOnce(&mut Fields<'_>),
    ) -> &mut Self {
        self.tag(tag);
        let mut payload = Vec::new();
        write(&mut Fields::new(&mut payload));
        let mut union = Vec::new();
        codec::put_len_field(&mut union, alternative, &payload);
        codec::put_len_field(self.out, tag, &union);
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_value_leaves_out_its_zero_fields_and_states_an_optional_field_that_is_present() {
        let mut out = Vec::new();
        Fields::new(&mut out)
            .uint(1, 0)
            .uint(2, 300)
            .some_uint(3, Some(0))
            .some_uint(4, None)
            .int(5, -1)
            .flag(6, false)
            .text(7, "")
            .text(8, "ab")
            .record(9, |_| {})
            .some_record(10, Some(&()), |_, _| {})
            .uints(11, &[1, 2])
            .choice(12, 2, |fields| {
                fields.uint(1, 5);
            });
        assert_eq!(
            out,
            [
                0x10, 0xac, 0x02, 0x18, 0x00, 0x28, 0x01, 0x42, 0x02, b'a', b'b', 0x52, 0x00, 0x5a,
                0x02, 0x01, 0x02, 0x62, 0x04, 0x12, 0x02, 0x08, 0x05
            ]
        );
    }

    #[test]
    #[should_panic(expected = "fields in the order of their tags")]
    fn fields_out_of_the_order_of_their_tags_are_a_bug() {
        let mut out = Vec::new();
        Fields::new(&mut out).uint(2, 1).uint(1, 1);
    }
}
