//! One frame per line in either direction. Size is checked before writing even the first byte.

use super::Error;
use comsolq_shared::connection::{BRIDGE_LIMIT, bridge_line};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::io::{self, BufRead, Write};
use std::time::SystemTime;

const VERSION: u32 = 1;
const PROGRAM: &str = env!("CARGO_PKG_VERSION");

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) enum Frame {
    Hello { version: u32, program: String, replay: bool },
    Ping { sent: i64 },
    Pong { sent: i64, clock: i64 },
    Call { id: u64, deadline: i64, method: String, body: Value },
    Reply { id: u64, result: Result<Value, Error> },
}

pub(super) fn now_ms() -> i64 {
    SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default().as_millis() as i64
}

impl Frame {
    pub(super) fn hello(replay: bool) -> Self {
        Self::Hello { version: VERSION, program: PROGRAM.into(), replay }
    }

    pub(super) fn check(self, local_replay: bool) -> Result<(), Error> {
        match self {
            Self::Hello { version, program, .. } if version != VERSION || program != PROGRAM => Err(Error::Version),
            Self::Hello { replay, .. } if replay != local_replay => Err(Error::Replay),
            Self::Hello { .. } => Ok(()),
            _ => Err(Error::Invalid),
        }
    }

    pub(super) fn read(input: &mut impl BufRead, bytes: &mut Vec<u8>) -> Result<Self, Error> {
        match bridge_line(input, bytes) {
            Ok(true) => serde_json::from_slice(bytes).map_err(|_| Error::Invalid),
            Err(e) if e.kind() == io::ErrorKind::InvalidData => Err(Error::Invalid),
            _ => Err(Error::Closed),
        }
    }

    pub(super) fn encode(&self, bytes: &mut Vec<u8>) -> Result<(), Error> {
        bytes.clear();
        serde_json::to_writer(Limited(bytes), self).map_err(|_| Error::Invalid)?;
        bytes.push(b'\n');
        Ok(())
    }
}

struct Limited<'a>(&'a mut Vec<u8>);

impl Write for Limited<'_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if buf.len() >= BRIDGE_LIMIT - self.0.len() {
            return Err(io::Error::other("The bridge message is too long."));
        }
        self.0.extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
