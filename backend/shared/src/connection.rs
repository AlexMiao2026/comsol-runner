//! One JSON line per message over a user-only local socket.

use crate::{Answer, Call};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use socket2::{Domain, SockAddr, Socket, Type};
use std::fmt;
use std::fs::{self, File, TryLockError};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::Shutdown;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Goes up when an older program could misunderstand a newer one.
const PROTOCOL: u32 = 9;
const SOCKET: &str = "engine.sock";
const LOCK: &str = "engine.lock";

/// The engine tells those who watch at least this often how things are.
pub const PULSE: Duration = Duration::from_secs(2);
/// After this long without a word the engine counts as gone.
pub const SILENCE: Duration = Duration::from_secs(5);
/// The bridge and the two engines use the same limit, including the final newline.
pub const BRIDGE_LIMIT: usize = 16 * 1024 * 1024;

pub const BLOCK_LIMIT: usize = 768 * 1024 + 1;

/// Return the JSON offset in a complete frame. The optional prefix is NUL, a
/// big-endian byte count and that many opaque bytes. Never forward a partial frame.
pub fn bridge_frame(input: &mut impl BufRead, frame: &mut Vec<u8>) -> io::Result<Option<usize>> {
    frame.clear();
    if input.fill_buf()?.first() == Some(&0) {
        let mut prefix = [0; 5];
        input.read_exact(&mut prefix)?;
        let len = u32::from_be_bytes(prefix[1..].try_into().unwrap()) as usize;
        if !(1..=BLOCK_LIMIT).contains(&len) {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "Invalid attachment length."));
        }
        frame.extend(prefix);
        frame.resize(5 + len, 0);
        input.read_exact(&mut frame[5..])?;
    }
    let offset = frame.len();
    let n = input.take((BRIDGE_LIMIT - offset) as u64).read_until(b'\n', frame)?;
    if n == 0 && offset == 0 {
        return Ok(None);
    }
    if n == 0 || frame.last() != Some(&b'\n') {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "An incomplete or oversized bridge message."));
    }
    Ok(Some(offset))
}

/// The runner's own folder, with its database and its socket. Tests name another one in `COMSOLQ_HOME`.
pub fn home() -> PathBuf {
    match std::env::var_os("COMSOLQ_HOME") {
        Some(folder) => folder.into(),
        None => std::env::home_dir().expect("this user has a home folder").join(".comsol-runner"),
    }
}

pub fn ask(home: &Path, call: &Call) -> Result<Answer, Unreachable> {
    let mut engine = Connection::open(home)?;
    engine.send(call)?;
    engine.receive()?.ok_or(Unreachable::NotRunning)
}

#[derive(Serialize, Deserialize)]
struct Greeting {
    protocol: u32,
}

pub struct Connection {
    reader: BufReader<Socket>,
    writer: Socket,
}

impl Connection {
    pub fn open(home: &Path) -> Result<Self, Unreachable> {
        let socket = stream()?;
        socket.connect(&SockAddr::unix(home.join(SOCKET))?).map_err(|_| Unreachable::NotRunning)?;
        let mut connection = Self::over(socket)?;
        connection.wait_at_most(Some(SILENCE))?;
        match connection.receive::<Greeting>()? {
            Some(Greeting { protocol: PROTOCOL }) => connection.wait_at_most(None)?,
            Some(Greeting { protocol }) => return Err(Unreachable::OtherVersion { engine: protocol }),
            None => return Err(Unreachable::NotRunning),
        }
        Ok(connection)
    }

    /// How long `receive` waits for a message. `None`: as long as it takes.
    pub fn wait_at_most(&self, time: Option<Duration>) -> io::Result<()> {
        self.writer.set_read_timeout(time)
    }

    fn over(socket: Socket) -> io::Result<Self> {
        Ok(Self { reader: BufReader::new(socket.try_clone()?), writer: socket })
    }

    /// Keep bytes already read with the greeting. Shutdown must also wake a blocked reader or writer.
    pub fn split(self) -> io::Result<(impl BufRead, impl Write, impl FnOnce())> {
        let control = self.writer.try_clone()?;
        Ok((self.reader, self.writer, move || {
            let _ = control.shutdown(Shutdown::Both);
        }))
    }

    pub fn send(&mut self, message: &impl Serialize) -> io::Result<()> {
        let mut line = serde_json::to_vec(message)?;
        line.push(b'\n');
        self.writer.write_all(&line)
    }

    /// The next message, or `None` when the other side is gone.
    pub fn receive<T: DeserializeOwned>(&mut self) -> io::Result<Option<T>> {
        let mut line = String::new();
        if self.reader.read_line(&mut line)? == 0 { Ok(None) } else { Ok(Some(serde_json::from_str(&line)?)) }
    }
}

/// The engine's side. While it exists no second engine can work in the same folder.
pub struct Listener {
    socket: Socket,
    _lock: File,
}

impl Listener {
    pub fn bind(home: &Path) -> io::Result<Self> {
        fs::create_dir_all(home)?;
        only_for_this_user(home)?;
        let lock = File::create(home.join(LOCK))?;
        lock.try_lock().map_err(|error| match error {
            TryLockError::WouldBlock => io::Error::new(io::ErrorKind::AddrInUse, "The engine is already running."),
            TryLockError::Error(error) => error,
        })?;
        // With the lock held, any existing socket is stale.
        let path = home.join(SOCKET);
        if let Err(error) = fs::remove_file(&path)
            && error.kind() != io::ErrorKind::NotFound
        {
            return Err(error);
        }
        let socket = stream()?;
        socket.bind(&SockAddr::unix(path)?)?;
        socket.listen(32)?;
        Ok(Self { socket, _lock: lock })
    }

    pub fn accept(&self) -> io::Result<Connection> {
        let (socket, _) = self.socket.accept()?;
        let mut connection = Connection::over(socket)?;
        connection.send(&Greeting { protocol: PROTOCOL })?;
        Ok(connection)
    }
}

fn stream() -> io::Result<Socket> {
    Socket::new(Domain::UNIX, Type::STREAM, None)
}

#[cfg(unix)]
fn only_for_this_user(home: &Path) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(home, fs::Permissions::from_mode(0o700))
}

/// A folder inside the user's own one is closed to other users on Windows already.
#[cfg(windows)]
fn only_for_this_user(_: &Path) -> io::Result<()> {
    Ok(())
}

#[derive(Debug)]
pub enum Unreachable {
    NotRunning,
    OtherVersion { engine: u32 },
    Broken(io::Error),
}

impl fmt::Display for Unreachable {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::NotRunning => write!(f, "The engine is not running."),
            Self::OtherVersion { engine } if *engine > PROTOCOL => {
                write!(f, "This program is older than the engine. Update it.")
            }
            Self::OtherVersion { .. } => write!(f, "The engine is older than this program. Restart it."),
            Self::Broken(error) => write!(f, "The connection to the engine broke: {error}"),
        }
    }
}

impl std::error::Error for Unreachable {}

impl From<io::Error> for Unreachable {
    fn from(error: io::Error) -> Self {
        Self::Broken(error)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::thread;

    fn folder(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("comsolq-{}-{name}", std::process::id()))
    }

    #[test]
    fn lines_go_both_ways() {
        let home = folder("lines");
        assert!(matches!(Connection::open(&home), Err(Unreachable::NotRunning)));
        let listener = Listener::bind(&home).unwrap();
        let echo = thread::spawn(move || {
            let mut there = listener.accept().unwrap();
            while let Some(text) = there.receive::<String>().unwrap() {
                there.send(&text).unwrap();
            }
        });
        let mut here = Connection::open(&home).unwrap();
        for text in ["one", "zwei\nZeilen", &"\u{4e2d}".repeat(100_000)] {
            here.send(&text).unwrap();
            assert_eq!(here.receive::<String>().unwrap().unwrap(), text);
        }
        drop(here);
        echo.join().unwrap();
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn one_engine_at_a_time_and_a_crash_leaves_nothing_in_the_way() {
        let home = folder("lock");
        let first = Listener::bind(&home).unwrap();
        assert_eq!(Listener::bind(&home).err().unwrap().kind(), io::ErrorKind::AddrInUse);
        drop(first); // the socket's file stays, as after a crash
        assert!(home.join(SOCKET).exists());
        drop(Listener::bind(&home).unwrap());
        fs::remove_dir_all(home).unwrap();
    }
}
