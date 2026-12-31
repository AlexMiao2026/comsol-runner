//! Only a fully synced line is visible. The index stays local and is rebuilt
//! from the journal after a helper restart.
use super::{Event, Record, Update, paths};
use std::fs::File;
use std::io::{self, BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

const LIMIT: u64 = 12 * 1024 * 1024;

pub(super) struct Journal {
    file: File,
    offsets: Vec<u64>,
    pub finished: bool,
    pub identity: Option<(u32, u64)>,
    failed: Option<String>,
    pub detached: Option<String>,
}

impl Journal {
    pub fn open(dir: &Path) -> io::Result<Self> {
        let path = dir.join("events.jsonl");
        if !paths::exists(&path)? {
            File::create_new(&path)?;
        }
        let file = paths::open_checked(&path, true)?;
        let mut reader = BufReader::new(file.try_clone()?);
        let mut journal =
            Self { file, offsets: vec![0], finished: false, identity: None, failed: None, detached: None };
        let mut line = Vec::new();
        loop {
            line.clear();
            let len = reader.by_ref().take(LIMIT + 1).read_until(b'\n', &mut line)? as u64;
            if len == 0 {
                break;
            }
            if len > LIMIT {
                return Err(io::Error::other("A saved event is too large."));
            }
            if !line.ends_with(b"\n") {
                // The helper stopped during this write. It was never offered to the queue.
                let repair = File::options().write(true).open(&path)?;
                if paths::identity(&repair)? != paths::identity(&journal.file)? {
                    return Err(io::Error::other("The run journal changed."));
                }
                repair.set_len(*journal.offsets.last().unwrap())?;
                break;
            }
            let record: Record = serde_json::from_slice(&line)?;
            if journal.finished || record.sequence != journal.offsets.len() as u64 {
                return Err(io::Error::other("The saved events are out of sequence."));
            }
            if journal.identity.is_some() && matches!(record.update, Update::Event(Event::Started { .. })) {
                return Err(io::Error::other("The saved attempt contains more than one process."));
            }
            journal.index(&record, len);
        }
        Ok(journal)
    }

    fn index(&mut self, record: &Record, len: u64) {
        match record.update {
            Update::Event(Event::Started { pid, created }) => self.identity = Some((pid, created)),
            Update::End(_) => self.finished = true,
            _ => {}
        }
        self.offsets.push(self.offsets.last().unwrap() + len);
    }

    pub fn count(&self) -> u64 {
        self.offsets.len() as u64 - 1
    }

    pub fn append(&mut self, update: Update) -> io::Result<()> {
        if let Some(error) = &self.failed {
            return Err(io::Error::other(error.clone()));
        }
        if let Update::Event(Event::Started { pid, created }) = &update
            && let Some(identity) = self.identity
        {
            // The recovered monitor announces the same child again.
            if identity != (*pid, *created) {
                return Err(io::Error::other("The process changed during recovery."));
            }
            return Ok(());
        }
        self.write(update).map_err(|error| {
            // A partial write can leave the file ahead of the index. Refuse reads and receipts until reopen.
            let reason = format!(
                "Cannot save a run event. Check storage on the helper computer, then restart the helper to reopen the saved journal. {error}"
            );
            self.failed = Some(reason.clone());
            io::Error::new(error.kind(), reason)
        })
    }

    fn write(&mut self, update: Update) -> io::Result<()> {
        let at_ms = SystemTime::now().duration_since(UNIX_EPOCH).map_err(io::Error::other)?.as_millis() as i64;
        let record = Record { sequence: self.count() + 1, at_ms, update };
        let mut bytes = serde_json::to_vec(&record)?;
        bytes.push(b'\n');
        if self.finished || bytes.len() as u64 > LIMIT {
            return Err(io::Error::other("Cannot add this event to the run journal."));
        }
        if self.file.seek(SeekFrom::End(0))? != *self.offsets.last().unwrap() {
            return Err(io::Error::other("The run journal changed."));
        }
        self.file.write_all(&bytes)?;
        self.file.sync_data()?;
        self.index(&record, bytes.len() as u64);
        Ok(())
    }

    pub fn read(&mut self, after: u64) -> io::Result<Vec<Record>> {
        if let Some(error) = &self.failed {
            return Err(io::Error::other(error.clone()));
        }
        if after > self.count() {
            return Err(io::Error::other("The saved position is past the last event."));
        }
        let offsets = &self.offsets[after as usize..];
        let mut records = Vec::new();
        self.file.seek(SeekFrom::Start(offsets[0]))?;
        for pair in offsets.windows(2).take(64) {
            if pair[1] - offsets[0] > LIMIT {
                break;
            }
            let mut bytes = vec![0; (pair[1] - pair[0]) as usize];
            self.file.read_exact(&mut bytes)?;
            let record: Record = serde_json::from_slice(&bytes)?;
            if record.sequence != after + 1 + records.len() as u64 {
                return Err(io::Error::other("The run journal changed."));
            }
            records.push(record);
        }
        Ok(records)
    }
}
