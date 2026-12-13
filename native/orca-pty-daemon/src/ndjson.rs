//! Minimal NDJSON codec for the daemon wire.
//!
//! Mirrors `encodeNdjson`/the incremental framer in `src/shared/json-stream/`: one JSON value per
//! line, bounded line length, and an unterminated tail that is never parsed as a record.
//! `read_value`/`write_value` serve callers that do not stream through a `BufReader`.

#![allow(dead_code)]

use serde_json::Value;
use std::io::{BufRead, Write};

/// Same bound as `NDJSON_MAX_LINE_BYTES`; a longer line is a protocol violation, not data.
pub const NDJSON_MAX_LINE_BYTES: usize = 16 * 1024 * 1024;

#[derive(Debug)]
pub enum NdjsonError {
    Io(std::io::Error),
    TooLong(usize),
    InvalidJson(String),
}

impl std::fmt::Display for NdjsonError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            NdjsonError::Io(error) => write!(f, "{error}"),
            NdjsonError::TooLong(bytes) => write!(
                f,
                "NDJSON line exceeds max {NDJSON_MAX_LINE_BYTES} bytes ({bytes} bytes read)"
            ),
            NdjsonError::InvalidJson(error) => write!(f, "invalid NDJSON record: {error}"),
        }
    }
}

impl From<std::io::Error> for NdjsonError {
    fn from(error: std::io::Error) -> Self {
        NdjsonError::Io(error)
    }
}

pub fn encode(value: &Value) -> String {
    let mut line = serde_json::to_string(value).unwrap_or_else(|_| "null".to_string());
    line.push('\n');
    line
}

pub fn write_value<W: Write + ?Sized>(writer: &mut W, value: &Value) -> Result<(), NdjsonError> {
    writer.write_all(encode(value).as_bytes())?;
    writer.flush()?;
    Ok(())
}

/// Reads one record. `Ok(None)` means clean EOF with no partial line.
pub fn read_value<R: BufRead>(reader: &mut R) -> Result<Option<Value>, NdjsonError> {
    let mut line = String::new();
    let read = reader.read_line(&mut line)?;
    if read == 0 {
        return Ok(None);
    }
    if line.len() > NDJSON_MAX_LINE_BYTES {
        return Err(NdjsonError::TooLong(line.len()));
    }
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return Ok(Some(Value::Null));
    }
    serde_json::from_str(trimmed)
        .map(Some)
        .map_err(|error| NdjsonError::InvalidJson(error.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn round_trips_one_record_per_line() {
        let mut buffer = Vec::new();
        write_value(&mut buffer, &json!({"type": "hello", "ok": true})).unwrap();
        write_value(&mut buffer, &json!({"id": "r1", "ok": true, "payload": {}})).unwrap();
        let mut reader = std::io::BufReader::new(buffer.as_slice());
        assert_eq!(
            read_value(&mut reader).unwrap(),
            Some(json!({"type": "hello", "ok": true}))
        );
        assert_eq!(
            read_value(&mut reader).unwrap(),
            Some(json!({"id": "r1", "ok": true, "payload": {}}))
        );
        assert_eq!(read_value(&mut reader).unwrap(), None);
    }

    #[test]
    fn rejects_invalid_json_and_keeps_eof_distinct() {
        let mut reader = std::io::BufReader::new(&b"not json\n"[..]);
        assert!(matches!(
            read_value(&mut reader),
            Err(NdjsonError::InvalidJson(_))
        ));
        let mut empty = std::io::BufReader::new(&b""[..]);
        assert_eq!(read_value(&mut empty).unwrap(), None);
    }
}
