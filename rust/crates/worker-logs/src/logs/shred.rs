use super::*;
use serde::Deserializer;
use serde::de::{MapAccess, Visitor};
use serde_json::value::RawValue;

pub(super) const INT: usize = 0;
pub(super) const FLOAT: usize = 1;
pub(super) const BOOL: usize = 2;
pub(super) const STR: usize = 3;
#[derive(Default, Debug)]
pub(super) struct Line {
    pub level: String,
    pub message: String,
    pub fields: BTreeMap<String, (usize, String)>,
    pub order: Vec<String>,
}

// Visit in source order. A later dotted key can replace a nested field
// (and vice versa). Preserve number and array spelling for display.
struct Object<'a> {
    line: &'a mut Line,
    prefix: String,
    depth: u8,
}
impl<'de> Visitor<'de> for Object<'_> {
    type Value = ();
    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("log object")
    }
    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<(), A::Error> {
        use serde::de::Error;
        let mut msg = None;
        while let Some((key, raw)) = map.next_entry::<String, &RawValue>()? {
            let name = format!("{}{key}", self.prefix);
            if name.len() > 256 {
                continue;
            }
            let s = raw.get();
            let first = s.as_bytes()[0];
            let text = || {
                if first == b'"' {
                    serde_json::from_str::<String>(s).map_err(A::Error::custom)
                } else {
                    Ok(s.to_owned())
                }
            };
            if self.depth == 1 {
                match name.as_str() {
                    "level" => {
                        self.line.level = if s == "null" {
                            String::new()
                        } else {
                            text()?.trim().to_uppercase()
                        };
                        continue;
                    }
                    "msg" => {
                        msg = if s == "null" { None } else { Some(text()?) };
                        continue;
                    }
                    "message" => {
                        self.line.message = if s == "null" { String::new() } else { text()? };
                        continue;
                    }
                    _ => {}
                }
            }
            let kind = match first {
                b'{' if self.depth < 8 => {
                    serde_json::Deserializer::from_str(s)
                        .deserialize_map(Object {
                            line: self.line,
                            prefix: format!("{name}."),
                            depth: self.depth + 1,
                        })
                        .map_err(A::Error::custom)?;
                    continue;
                }
                b'n' => {
                    self.line.fields.remove(&name);
                    continue;
                }
                b'[' | b'{' | b'"' => STR,
                b't' | b'f' => BOOL,
                _ if s.parse::<i64>().is_ok() => INT,
                _ => FLOAT,
            };
            self.line.order.push(name.clone());
            self.line.fields.insert(name, (kind, text()?));
        }
        if let Some(msg) = msg {
            self.line.message = msg
        }
        Ok(())
    }
}
pub(super) fn parse(raw: &[u8]) -> Line {
    let mut line = Line::default();
    let mut parser = serde_json::Deserializer::from_slice(raw);
    if parser
        .deserialize_map(Object {
            line: &mut line,
            prefix: String::new(),
            depth: 1,
        })
        .is_err()
    {
        return Line {
            message: String::from_utf8_lossy(raw).trim().to_owned(),
            ..Default::default()
        };
    }
    let mut seen = std::collections::BTreeSet::new();
    line.order.reverse();
    line.order
        .retain(|k| line.fields.contains_key(k) && seen.insert(k.clone()));
    line.order.reverse();
    line
}

// Most WAL searches only need the two top-level strings. Borrow those
// directly. Repeated keys, escapes and other JSON types use the full parser.
pub(super) fn summary(raw: &[u8], need_message: bool) -> Line {
    #[derive(serde::Deserialize)]
    struct Header<'a> {
        #[serde(borrow)]
        level: Option<&'a str>,
        #[serde(borrow)]
        msg: Option<&'a str>,
        #[serde(borrow)]
        message: Option<&'a str>,
    }
    if !raw.trim_ascii_start().starts_with(b"{") {
        return Line {
            message: if need_message {
                String::from_utf8_lossy(raw).trim().to_owned()
            } else {
                String::new()
            },
            ..Default::default()
        };
    }
    let Ok(header) = serde_json::from_slice::<Header>(raw) else {
        return parse(raw);
    };
    Line {
        level: header.level.unwrap_or_default().trim().to_uppercase(),
        message: if need_message {
            header.msg.or(header.message).unwrap_or_default().to_owned()
        } else {
            String::new()
        },
        ..Default::default()
    }
}

#[test]
fn summary_matches_full_parser() {
    for raw in [
        "  plain text\n",
        r#"{"level":" debug ","msg":"first","message":"other"}"#,
        r#"{"level":"info","level":"WARN","msg":null,"message":"other"}"#,
        r#"{"level":"\u0045rror","msg":"escaped\nmessage"}"#,
        r#"{"level":30,"msg":{"a":1}}"#,
        r#"{"level":null,"message":false}"#,
        r#"{"nested":{"level":"ignored"}}"#,
        r#"{"level":"warn","msg":"unfinished"#,
        r#"["warn","other"]"#,
    ] {
        let full = parse(raw.as_bytes());
        let short = summary(raw.as_bytes(), true);
        assert_eq!(
            (short.level, short.message),
            (full.level, full.message),
            "{raw}"
        );
    }
}
