use crate::{Policy, Store, invalid};
use blocklog::{Physical, Span};
use flate2::{Compression, read::MultiGzDecoder, write::GzEncoder};
use sha2::{Digest, Sha256};
use std::{
    cmp::Reverse,
    collections::BTreeMap,
    io::{self, Read, Write},
    sync::Arc,
};
use tokio::task;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Part {
    pub span: Span,
    pub hash: [u8; 32],
    pub compressed: bool,
}

impl Part {
    pub(crate) fn raw(span: Span, bytes: &[u8]) -> Self {
        Self {
            span,
            hash: Sha256::digest(bytes).into(),
            compressed: false,
        }
    }

    pub(crate) fn name(&self) -> String {
        let Span {
            start,
            end,
            chunk,
            offset,
        } = self.span;
        let suffix = if self.compressed { ".gz" } else { "" };
        format!(
            "{start:020}-{end:020}-{chunk:020}-{offset:020}-{}.bin{suffix}",
            hex::encode(self.hash)
        )
    }

    pub(crate) fn parse(name: &str) -> io::Result<Self> {
        let bad = || invalid("malformed backup object name");
        let raw = name.strip_suffix(".gz");
        let mut fields = raw
            .unwrap_or(name)
            .strip_suffix(".bin")
            .ok_or_else(bad)?
            .split('-');
        let mut number = || {
            fields
                .next()
                .ok_or_else(bad)?
                .parse::<u64>()
                .map_err(|_| bad())
        };
        let span = Span {
            start: number()?,
            end: number()?,
            chunk: number()?,
            offset: number()?,
        };
        let hash = fields.next().ok_or_else(bad)?;
        let mut bytes = [0; 32];
        hex::decode_to_slice(hash, &mut bytes).map_err(|_| bad())?;
        let part = Self {
            span,
            hash: bytes,
            compressed: raw.is_some(),
        };
        if span.end <= span.start
            || span.chunk == 0
            || span.offset > span.start
            || part.name() != name
        {
            return Err(bad());
        }
        Ok(part)
    }

    pub(crate) fn decode(&self, data: Vec<u8>) -> io::Result<Vec<u8>> {
        let size = self.span.end - self.span.start;
        let bytes = if self.compressed {
            let mut out = vec![];
            MultiGzDecoder::new(&data[..])
                .take(size.saturating_add(1))
                .read_to_end(&mut out)?;
            out
        } else {
            data
        };
        if bytes.len() as u64 != size || <[u8; 32]>::from(Sha256::digest(&bytes)) != self.hash {
            return Err(invalid("backup object size or checksum mismatch"));
        }
        Ok(bytes)
    }
}

pub(crate) fn ordered(mut parts: Vec<Part>) -> Vec<Part> {
    parts.sort_by_key(|p| (p.span.start, Reverse(p.span.end), !p.compressed));
    parts
}

#[derive(Clone, Debug)]
pub(crate) struct Destination {
    pub store: Arc<dyn Store>,
    pub prefix: String,
}

impl Destination {
    pub(crate) async fn inventory(
        &self,
        log: Arc<Physical>,
        known: BTreeMap<u64, Part>,
    ) -> io::Result<Inventory> {
        let keys = self.store.list(&self.prefix).await?;
        let parts = keys
            .iter()
            .map(|key| {
                Part::parse(
                    key.strip_prefix(&self.prefix)
                        .ok_or_else(|| invalid("wrong log prefix"))?,
                )
            })
            .collect::<io::Result<Vec<_>>>()?;
        task::spawn_blocking(move || Inventory::from_parts(&log, parts, known)).await?
    }

    pub(crate) async fn download(&self, part: &Part) -> io::Result<Vec<u8>> {
        let data = self
            .store
            .get(&format!("{}{}", self.prefix, part.name()))
            .await?;
        let part = part.clone();
        task::spawn_blocking(move || part.decode(data)).await?
    }

    pub(crate) async fn upload(&self, part: &Part, bytes: Vec<u8>) -> io::Result<()> {
        self.store
            .put(&format!("{}{}", self.prefix, part.name()), bytes)
            .await
    }

    pub(crate) async fn compact(&self, inputs: &[Part]) -> io::Result<Part> {
        let mut span = inputs[0].span;
        span.end = inputs.last().unwrap().span.end;
        let mut output = GzEncoder::new(Vec::new(), Compression::fast());
        let mut digest = Sha256::new();
        for part in inputs {
            let bytes = self.download(part).await?;
            (output, digest) = task::spawn_blocking(move || {
                digest.update(&bytes);
                output.write_all(&bytes)?;
                io::Result::Ok((output, digest))
            })
            .await??;
        }
        let compressed = task::spawn_blocking(move || output.finish()).await??;
        let part = Part {
            span,
            hash: digest.finalize().into(),
            compressed: true,
        };
        self.upload(&part, compressed).await?;
        Ok(part)
    }
}

#[derive(Default, Debug)]
pub(crate) struct Inventory {
    pub parts: BTreeMap<u64, Part>,
    pub through: u64,
    // On restart, confirm the existing replacement before removing redundant inputs.
    pub redundant: Vec<(Part, Part)>,
}

impl Inventory {
    fn from_parts(
        log: &Physical,
        parts: Vec<Part>,
        known: BTreeMap<u64, Part>,
    ) -> io::Result<Self> {
        let mut result = Self::default();
        for part in ordered(parts) {
            if part.span.end > log.durable() {
                return Err(invalid("remote backup extends past local log"));
            }
            // The log is append-only and objects are immutable. A periodic
            // listing only needs to check new ranges against the local log.
            if known.get(&part.span.start) != Some(&part) {
                let bytes = log.read(part.span)?;
                if Part::raw(part.span, &bytes).hash != part.hash {
                    return Err(invalid("remote history differs from local log"));
                }
            }
            if let Some((_, prev)) = result.parts.last_key_value()
                && prev.span.end >= part.span.end
            {
                result.redundant.push((prev.clone(), part));
            } else {
                result.insert(part);
            }
        }
        Ok(result)
    }

    pub(crate) fn insert(&mut self, part: Part) {
        self.parts.insert(part.span.start, part);
        while let Some((_, p)) = self.parts.range(..=self.through).next_back()
            && p.span.end > self.through
        {
            self.through = p.span.end;
        }
    }

    pub(crate) fn budget(&self, limit: u64) -> u64 {
        self.parts
            .range(self.through..)
            .next()
            .map_or(limit, |(&next, _)| limit.min(next - self.through))
    }

    pub(crate) fn plan(&self, policy: &Policy) -> Option<Vec<Part>> {
        let mut plan: Vec<Part> = Vec::new();
        for p in self.parts.values() {
            if p.span.end > self.through {
                break;
            }
            if p.compressed
                || plan.last().is_some_and(|prev| {
                    prev.span.chunk != p.span.chunk || prev.span.end != p.span.start
                })
            {
                if plan.len() >= 2 {
                    return Some(plan);
                }
                plan.clear();
            }
            if p.compressed {
                continue;
            }
            plan.push(p.clone());
            if plan.len() >= 2
                && (plan.len() >= policy.compact_count
                    || p.span.end - plan[0].span.start >= policy.compact_bytes)
            {
                return Some(plan);
            }
        }
        None
    }
}
