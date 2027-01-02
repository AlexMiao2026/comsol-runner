//! A file transfer grants access to one registered list in one direction.
//! No path, folder creation request or delete request goes over the relay.

mod manifest;
mod stage;
#[cfg(test)]
mod tests;

pub use manifest::{Entry, Manifest, copy_stable, manifest, names, validate, verify};

use crate::relay::Peer;
use base64::{Engine, prelude::BASE64_STANDARD};
use manifest::Source;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use stage::Stage;
use std::collections::HashMap;
use std::io;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const CHUNK: u64 = 768 * 1024; // Exactly one MiB in base64.
const TIMEOUT: Duration = Duration::from_secs(45);

fn token() -> io::Result<String> {
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes).map_err(|e| io::Error::other(e.to_string()))?;
    Ok(base64::prelude::BASE64_URL_SAFE_NO_PAD.encode(bytes))
}

fn digest(files: &Manifest) -> Result<String, String> {
    let mut hash = Sha256::new();
    serde_json::to_writer(&mut hash, files).map_err(|e| e.to_string())?;
    Ok(format!("{:x}", hash.finalize()))
}

fn decode(data: &str) -> Result<Vec<u8>, String> {
    if data.len() > CHUNK as usize * 4 / 3 {
        return Err("The transfer block is too large.".into());
    }
    BASE64_STANDARD.decode(data).map_err(|_| "Invalid transfer data.".into())
}

#[derive(Clone, Copy, Default, Deserialize, Serialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
struct Cursor {
    index: usize,
    offset: u64,
}

/// Combine short files without changing the block limit or per-file verification.
/// Both peers have already agreed on the manifest, so boundaries need no wire metadata.
fn blocks(files: &Manifest, cursor: Cursor) -> io::Result<(Vec<(Cursor, usize)>, Cursor)> {
    let mut next = cursor;
    let mut room = CHUNK;
    let mut parts = Vec::new();
    while let Some(entry) = files.get(next.index) {
        if next.offset > entry.bytes
            || (next.offset > 0 && next.offset == entry.bytes)
            || !next.offset.is_multiple_of(CHUNK)
        {
            return Err(io::Error::other("Invalid transfer offset."));
        }
        let len = (entry.bytes - next.offset).min(CHUNK);
        if len > room {
            break;
        }
        parts.push((next, len as usize));
        room -= len;
        next.offset += len;
        if next.offset == entry.bytes {
            next = Cursor { index: next.index + 1, offset: 0 };
        }
        if room == 0 || parts.len() == 32 {
            break;
        }
    }
    if parts.is_empty() {
        return Err(io::Error::other("Unknown transfer file."));
    }
    Ok((parts, next))
}

fn read_block(source: &Source, files: &Manifest, cursor: Cursor) -> io::Result<(String, Cursor)> {
    let (parts, next) = blocks(files, cursor)?;
    let mut bytes = source.read(cursor.index, cursor.offset)?;
    for (part, _) in &parts[1..] {
        bytes.extend(source.read(part.index, part.offset)?);
    }
    Ok((BASE64_STANDARD.encode(bytes), next))
}

fn write_block(stage: &mut Stage, files: &Manifest, cursor: Cursor, data: &[u8]) -> io::Result<()> {
    let (parts, _) = blocks(files, cursor)?;
    if parts.iter().map(|p| p.1).sum::<usize>() != data.len() {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "Unexpected transfer block."));
    }
    let mut start = 0;
    for (part, len) in parts {
        stage.write(files, part, &data[start..start + len])?;
        start += len;
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    token: String,
    digest: String,
    cursor: Option<Cursor>,
    data: Option<String>,
}

enum Direction {
    Incoming(Manifest, Box<Stage>),
    Outgoing(Source, Manifest),
}

struct Transaction {
    digest: String,
    direction: Direction,
}

type Registry = HashMap<String, Arc<Mutex<Option<Transaction>>>>;

/// Keep this registry across reconnects. Revoke each token once the caller has accepted or abandoned the transfer.
#[derive(Clone, Default)]
pub struct Transfers(Arc<Mutex<Registry>>);

impl Transfers {
    fn register(&self, transaction: Transaction) -> Result<String, String> {
        let token = token().map_err(|e| e.to_string())?;
        let mut entries = self.0.lock().unwrap();
        if entries.len() >= 128 || entries.contains_key(&token) {
            return Err("Cannot register another transfer.".into());
        }
        entries.insert(token.clone(), Arc::new(Mutex::new(Some(transaction))));
        Ok(token)
    }

    /// The caller supplies a new folder name in an existing private directory.
    pub fn incoming(&self, destination: &Path, files: Manifest) -> Result<String, String> {
        validate(&files)?;
        let stage = Stage::new(destination).map_err(|e| e.to_string())?;
        self.register(Transaction { digest: digest(&files)?, direction: Direction::Incoming(files, Box::new(stage)) })
    }

    pub fn outgoing(&self, source: &Path, files: Manifest) -> Result<String, String> {
        validate(&files)?;
        let source = Source::new(source, &files).map_err(|e| e.to_string())?;
        self.register(Transaction { digest: digest(&files)?, direction: Direction::Outgoing(source, files) })
    }

    pub fn revoke(&self, token: &str) {
        let removed = self.0.lock().unwrap().remove(token);
        // Drain any in-flight block before the caller can move or discard the files.
        if let Some(entry) = removed {
            entry.lock().unwrap().take();
        }
    }

    /// Route only transfer.* methods here, off the engine thread.
    pub fn handle(&self, method: &str, body: Value) -> Result<Value, String> {
        let request: Request = serde_json::from_value(body).map_err(|_| "Invalid transfer request.")?;
        let transaction = self.0.lock().unwrap().get(&request.token).cloned().ok_or("Unknown transfer.")?;
        let mut transaction = transaction.lock().unwrap();
        let transaction = transaction.as_mut().ok_or("Unknown transfer.")?;
        if transaction.digest != request.digest {
            return Err("The transfer list changed.".into());
        }
        match (&mut transaction.direction, method, request.cursor, request.data) {
            (Direction::Incoming(_, stage), "transfer.position", None, None) => Ok(json!(stage.cursor)),
            (Direction::Incoming(files, stage), "transfer.write", Some(cursor), Some(data)) => {
                write_block(stage, files, cursor, &decode(&data)?).map_err(|e| e.to_string())?;
                Ok(Value::Null)
            }
            (Direction::Incoming(files, stage), "transfer.commit", None, None) => {
                stage.commit(files).map_err(|e| e.to_string())?;
                Ok(Value::Null)
            }
            (Direction::Outgoing(..), "transfer.open", None, None) => Ok(Value::Null),
            (Direction::Outgoing(source, files), "transfer.read", Some(cursor), None) => {
                let (data, _) = read_block(source, files, cursor).map_err(|e| e.to_string())?;
                Ok(Value::String(data))
            }
            _ => Err("Invalid transfer request.".into()),
        }
    }
}

/// Copy a sibling attempt's inputs into a fresh, private stage. As for an upload,
/// publish only after checking each new file against the requested SHA-256.
pub(super) fn copy_verified(source: &Path, destination: &Path, files: &Manifest) -> io::Result<()> {
    validate(files).map_err(io::Error::other)?;
    let source = Source::new(source, files)?;
    let mut stage = Stage::new(destination)?;
    while stage.cursor.index < files.len() {
        let cursor = stage.cursor;
        let data = source.read(cursor.index, cursor.offset)?;
        stage.write(files, cursor, &data)?;
    }
    stage.commit(files)
}

/// After a disconnect the receiver's position is authoritative, including a commit whose reply was lost.
pub fn push(peer: &Peer, token: &str, source: &Path, files: &Manifest) -> Result<(), String> {
    validate(files)?;
    let digest = digest(files)?;
    let ticket = json!({ "token": token, "digest": digest });
    let position = peer.call("transfer.position", ticket.clone(), TIMEOUT)?;
    let mut cursor: Cursor = serde_json::from_value(position).map_err(|_| "Invalid transfer position.")?;
    if cursor.index < files.len() {
        let source = Source::new(source, files).map_err(|e| e.to_string())?;
        while cursor.index < files.len() {
            let (data, next) = read_block(&source, files, cursor).map_err(|e| e.to_string())?;
            let mut request = json!({ "token": token, "digest": digest, "cursor": cursor });
            request["data"] = Value::String(data);
            peer.call("transfer.write", request, TIMEOUT)?;
            cursor = next;
        }
    }
    if cursor.index != files.len() || cursor.offset != 0 {
        return Err("Invalid transfer position.".into());
    }
    peer.call("transfer.commit", ticket, TIMEOUT)?;
    Ok(())
}

/// A failed pull discards only its own staging files. The sender keeps the originals until a separate receipt.
pub fn pull(peer: &Peer, token: &str, destination: &Path, files: &Manifest) -> Result<(), String> {
    pull_checked(peer, token, destination, files).map_err(|error| match error {
        PullError::Invalid(message) => message,
        PullError::Relay(error) => error.to_string(),
        PullError::Local(error) => error.to_string(),
    })
}

pub(crate) enum PullError {
    Invalid(String),
    Relay(crate::relay::Error),
    Local(io::Error),
}

pub(crate) fn pull_checked(peer: &Peer, token: &str, destination: &Path, files: &Manifest) -> Result<(), PullError> {
    use PullError::{Invalid, Local, Relay};
    validate(files).map_err(Invalid)?;
    let digest = digest(files).map_err(Invalid)?;
    peer.call_checked("transfer.open", json!({ "token": token, "digest": digest }), TIMEOUT).map_err(Relay)?;
    let mut stage = Stage::new(destination).map_err(Local)?;
    while stage.cursor.index < files.len() {
        let cursor = stage.cursor;
        let request = json!({ "token": token, "digest": digest, "cursor": cursor });
        let response = peer.call_checked("transfer.read", request, TIMEOUT).map_err(Relay)?;
        let block = response.as_str().ok_or_else(|| Invalid("Invalid transfer reply.".into()))?;
        let bytes = decode(block).map_err(Invalid)?;
        write_block(&mut stage, files, cursor, &bytes).map_err(|error| match error.kind() {
            io::ErrorKind::InvalidData => Invalid(error.to_string()),
            _ => Local(error),
        })?;
    }
    stage.commit(files).map_err(Local)
}
