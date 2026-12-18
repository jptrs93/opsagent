//! Only the worker and the requesting client encode or decode LogResults.
//! The primary forwards the compressed payload across the two exchanges.
use crate::{Client, Error, framing, msg, payload::*};
use datamodel::Record;
use flate2::{bufread::GzDecoder, write::GzEncoder};
use std::io::{self, Read, Write};

const MIN_SIZE: usize = 2048;

/// Build a worker reply on the query thread, before queuing it for transport.
pub fn reply(rows: LogResults, accepted: Option<Compression>) -> io::Result<msg::QueryLogs> {
    let Some(algorithm) = accepted else {
        return Ok(msg::QueryLogs::Result(rows));
    };
    let bytes = rows.encoded();
    // Keep the original worker-to-primary limit even for compressible data.
    if bytes.len() > framing::SESSION_LIMIT {
        return Err(io::Error::other(
            "log result exceeds the worker message limit",
        ));
    }
    if bytes.len() < MIN_SIZE {
        return Ok(msg::QueryLogs::Result(rows));
    }
    let data = match algorithm {
        Compression::Gzip => {
            let mut encoder = GzEncoder::new(Vec::new(), flate2::Compression::fast());
            encoder.write_all(&bytes)?;
            encoder.finish()?
        }
    };
    // Allow for the algorithm, size and length prefixes of the wrapper.
    if data.len() + 16 >= bytes.len() {
        return Ok(msg::QueryLogs::Result(rows));
    }
    Ok(msg::QueryLogs::CompressedResult(CompressedPayload {
        algorithm,
        uncompressed_size: bytes.len() as u32,
        data,
    }))
}

fn decompress(payload: CompressedPayload) -> Result<LogResults, protocol::Error> {
    use protocol::Error::Malformed;
    let size = payload.uncompressed_size as usize;
    if size > framing::SESSION_LIMIT {
        return Err(Malformed);
    }
    let mut bytes = Vec::new();
    match payload.algorithm {
        Compression::Gzip => {
            let mut reader = GzDecoder::new(payload.data.as_slice());
            // Read one extra byte to detect a false size and verify the trailer.
            reader
                .by_ref()
                .take(size as u64 + 1)
                .read_to_end(&mut bytes)
                .map_err(|_| Malformed)?;
            if bytes.len() != size || !reader.into_inner().is_empty() {
                return Err(Malformed);
            }
        }
    }
    Ok(LogResults::decode(&bytes)?)
}

impl Client {
    pub async fn deployment_logs(&self, input: LogQuery) -> Result<LogResults, Error> {
        let accepted = input.accept_compression;
        match self.deployment_logs_wire(input)?.next().await? {
            msg::DeploymentLogs::Result(rows) => Ok(rows),
            msg::DeploymentLogs::CompressedResult(payload)
                if accepted == Some(payload.algorithm) =>
            {
                Ok(decompress(payload)?)
            }
            msg::DeploymentLogs::Refused(e) => Err(e.into()),
            _ => Err(protocol::Error::UnexpectedMessage.into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn logs() -> LogResults {
        LogResults {
            records: vec![LogRecord {
                message: "a repeated log message".repeat(500),
                ..Default::default()
            }],
            ..Default::default()
        }
    }

    #[test]
    fn compression_requires_opt_in_and_a_large_result() {
        let rows = logs();
        assert_eq!(
            reply(rows.clone(), None).unwrap(),
            msg::QueryLogs::Result(rows)
        );
        let small = LogResults::default();
        assert_eq!(
            reply(small.clone(), Some(Compression::Gzip)).unwrap(),
            msg::QueryLogs::Result(small)
        );
    }

    #[test]
    fn compressed_logs_require_one_complete_stream_of_the_declared_size() {
        let msg::QueryLogs::CompressedResult(payload) =
            reply(logs(), Some(Compression::Gzip)).unwrap()
        else {
            panic!()
        };
        assert_eq!(decompress(payload.clone()).unwrap(), logs());
        let invalid = |p| assert_eq!(decompress(p), Err(protocol::Error::Malformed));
        for size in [
            payload.uncompressed_size - 1,
            payload.uncompressed_size + 1,
            framing::SESSION_LIMIT as u32 + 1,
        ] {
            invalid(CompressedPayload {
                uncompressed_size: size,
                ..payload.clone()
            });
        }
        let mut trailing = payload.clone();
        trailing.data.push(0);
        invalid(trailing);
        let mut truncated = payload.clone();
        truncated.data.pop();
        invalid(truncated);
        let mut corrupt = payload;
        let crc = corrupt.data.len() - 8;
        corrupt.data[crc] ^= 1;
        invalid(corrupt);
    }
}
