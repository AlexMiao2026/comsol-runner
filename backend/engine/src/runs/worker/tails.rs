//! The live tail is disposable. Only the verified output transfer publishes complete logs.
use super::{check_folder, open_regular};
use crate::runs::command::{BATCH_LOG, SCRIPT_LOG};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::{Arc, Mutex};

const LIMIT: u64 = 256 * 1024;
const NAMES: [&str; 2] = [BATCH_LOG, SCRIPT_LOG];

#[derive(Serialize, Deserialize)]
pub(super) struct Chunk {
    offset: u64,
    data: String,
}

pub(super) type Changes = [Option<Chunk>; 2];

pub(super) fn read(folder: &Path, offsets: [u64; 2]) -> Changes {
    // An exclusive log handle or a move during collection must never stop a control request.
    std::array::from_fn(|i| {
        let (offset, bytes) = chunk(folder, NAMES[i], offsets[i]).ok()??;
        Some(Chunk { offset, data: STANDARD.encode(bytes) })
    })
}

fn chunk(folder: &Path, name: &str, after: u64) -> io::Result<Option<(u64, Vec<u8>)>> {
    check_folder(folder)?;
    let mut file = open_regular(&folder.join(name))?;
    let len = file.metadata()?.len();
    if len == after {
        return Ok(None);
    }
    let start = if after > len { 0 } else { after }.max(len.saturating_sub(LIMIT));
    file.seek(SeekFrom::Start(start))?;
    let mut bytes = Vec::new();
    file.take(len - start).read_to_end(&mut bytes)?;
    Ok(Some((start, bytes)))
}

// Live and archived logs use the same bound and omit the same partial first line.
fn add_lines(result: &mut Vec<String>, name: &str, bytes: &[u8], trimmed: bool, count: u32) {
    let text = String::from_utf8_lossy(bytes);
    let mut lines: Vec<_> = text.lines().skip(usize::from(trimmed)).collect();
    lines.drain(..lines.len().saturating_sub(count as usize));
    if !lines.is_empty() {
        result.push(name.to_string());
        result.extend(lines.into_iter().map(str::to_owned));
    }
}

pub fn log_lines(folder: &Path, count: u32) -> io::Result<Vec<String>> {
    let mut result = vec![];
    for name in NAMES {
        match chunk(folder, name, 0) {
            Ok(Some((offset, bytes))) => add_lines(&mut result, name, &bytes, offset > 0, count),
            Ok(None) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
    }
    Ok(result)
}

#[derive(Default)]
struct Buffer {
    end: u64,
    bytes: Vec<u8>,
}

#[derive(Clone, Default)]
pub struct Tails(Arc<Mutex<[Buffer; 2]>>);

impl Tails {
    pub fn offsets(&self) -> [u64; 2] {
        let logs = self.0.lock().unwrap();
        [logs[0].end, logs[1].end]
    }

    pub(super) fn append(&self, changes: Changes) -> Result<(), String> {
        for (i, part) in changes.into_iter().enumerate() {
            let Some(part) = part else { continue };
            let bytes = STANDARD.decode(part.data).map_err(|_| "Invalid worker log data.")?;
            if bytes.len() as u64 > LIMIT {
                return Err("Worker log update too large.".into());
            }
            let end = part.offset.checked_add(bytes.len() as u64).ok_or("Invalid log offset.")?;
            let mut logs = self.0.lock().unwrap();
            let log = &mut logs[i];
            if log.end != part.offset {
                log.bytes.clear();
            }
            log.end = end;
            let trim = (log.bytes.len() + bytes.len()).saturating_sub(LIMIT as usize);
            log.bytes.drain(..trim);
            log.bytes.extend(bytes);
        }
        Ok(())
    }

    pub fn lines(&self, count: u32) -> Vec<String> {
        let mut result = vec![];
        let logs = self.0.lock().unwrap();
        for (name, log) in NAMES.iter().zip(logs.iter()) {
            add_lines(&mut result, name, &log.bytes, log.end > log.bytes.len() as u64, count);
        }
        result
    }
}

#[test]
fn only_new_bytes_cross_the_link_and_a_replaced_log_resets() -> io::Result<()> {
    use std::fs;
    let home = tempfile::tempdir()?;
    let dir = home.path().canonicalize()?;
    let tail = Tails::default();
    let path = dir.join(BATCH_LOG);
    fs::write(&path, "one\r\ntw")?;
    tail.append(read(&dir, tail.offsets())).unwrap();
    assert!(read(&dir, tail.offsets()).iter().all(Option::is_none));
    fs::write(&path, "one\r\ntwo\n")?;
    fs::write(dir.join(SCRIPT_LOG), "three")?;
    let changes = read(&dir, tail.offsets());
    assert_eq!(changes[0].as_ref().unwrap().offset, 7);
    tail.append(changes).unwrap();
    assert_eq!(tail.lines(1), [BATCH_LOG, "two", SCRIPT_LOG, "three"]);
    fs::write(&path, "new")?;
    tail.append(read(&dir, tail.offsets())).unwrap();
    assert_eq!(tail.lines(4), [BATCH_LOG, "new", SCRIPT_LOG, "three"]);
    fs::write(&path, format!("{}\nlast\n", "x".repeat(LIMIT as usize + 10)))?;
    tail.append(read(&dir, tail.offsets())).unwrap();
    assert_eq!(tail.lines(4), [BATCH_LOG, "last", SCRIPT_LOG, "three"]);
    assert_eq!(tail.lines(4), log_lines(&dir, 4)?);
    Ok(())
}
