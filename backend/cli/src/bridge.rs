//! An SSH session carries just the helper's messages. It never owns the helper process.

use comsolq_shared::connection::{Connection, bridge_frame, home};
use comsolq_shared::settings::{Control, Pin, Request};
use comsolq_shared::{Answer, Call, OWNER, starting};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::ExitCode;
use std::sync::mpsc;
use std::thread;

pub fn run(arguments: &[String]) -> ExitCode {
    if arguments == ["--helper-control"] {
        return match control(&home(), io::stdin()) {
            Ok(()) => {
                println!("ok");
                ExitCode::SUCCESS
            }
            Err(error) => {
                eprintln!("Helper control failed. {error}");
                ExitCode::FAILURE
            }
        };
    }
    if !arguments.is_empty() {
        eprintln!("Use comsolq bridge without options.");
        return ExitCode::FAILURE;
    }
    match relay(&home(), BufReader::new(io::stdin()), io::stdout()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("The helper connection failed. {error}");
            ExitCode::FAILURE
        }
    }
}

/// No path or command comes from the caller. A fresh folder must never start a queue.
fn control(folder: &Path, input: impl Read) -> Result<(), Box<dyn std::error::Error>> {
    let control: Control = serde_json::from_reader(input.take(32768))?;
    let identity = folder.join("helper.json");
    let metadata = identity.symlink_metadata()?;
    if !metadata.is_file() || metadata.len() > 16384 || folder.join("runner.db").try_exists()? {
        return Err("Expected an existing helper.".into());
    }
    let pin: Pin = serde_json::from_reader(std::fs::File::open(identity)?)?;
    let replay = std::env::var_os("COMSOLQ_REPLAY").is_some()
        && std::env::var_os("COMSOLQ_HOME").is_some()
        && folder.canonicalize()?.starts_with(std::env::temp_dir().canonicalize()?);
    if pin != control.pin
        || pin.replay != replay
        || (!replay && !starting::installed(folder))
        || std::env::var_os("COMSOLQ_REPLAY_HELPERS").is_some()
        || !folder.join("bridge").symlink_metadata()?.is_dir()
    {
        return Err("This is not the registered helper.".into());
    }
    if let Some(token) = control.stop {
        let mut helper = Connection::open(folder)?;
        helper.wait_at_most(Some(std::time::Duration::from_secs(10)))?;
        helper.send(&Call { who: OWNER.into(), command: None, request: Request::QuitHelper { token }.into() })?;
        if !matches!(helper.receive::<Answer>()?, Some(Answer::Done { .. })) {
            return Err("The helper did not confirm shutdown.".into());
        }
        crate::settings::wait_for_exit(folder).map_err(|e| e.text)?;
    } else {
        starting::start(folder)?;
    }
    Ok(())
}

fn relay(
    folder: &Path,
    input: impl BufRead + Send + 'static,
    output: impl Write + Send + 'static,
) -> Result<(), Box<dyn std::error::Error>> {
    let connection = Connection::open(&folder.join("bridge"))?;
    let (reader, writer, close) = connection.split()?;
    let (ended, events) = mpsc::channel();
    let sent = ended.clone();
    thread::spawn(move || sent.send(copy(input, writer)));
    thread::spawn(move || ended.send(copy(reader, output)));
    // SSH may leave stdin open or stop reading stdout. End this process on the first broken pipe.
    let result = events.recv();
    close();
    result??;
    Ok(())
}

fn copy(mut input: impl BufRead, mut output: impl Write) -> io::Result<()> {
    let mut line = Vec::new();
    while bridge_frame(&mut input, &mut line)?.is_some() {
        output.write_all(&line)?;
        output.flush()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use comsolq_shared::connection::{Listener, SILENCE};
    use serde_json::{Value, json};
    use std::fs;

    #[test]
    fn socket_and_stdio_exchange_frames_without_the_local_greeting() {
        let temp = std::env::temp_dir();
        let root = temp.join(format!("cq-bridge-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let listener = Listener::bind(&root.join("bridge")).unwrap();
        let (stdin, mut input) = io::pipe().unwrap();
        let (output, stdout) = io::pipe().unwrap();
        let folder = root.clone();
        let bridge = thread::spawn(move || relay(&folder, BufReader::new(stdin), stdout).unwrap());
        let mut helper = listener.accept().unwrap();
        helper.wait_at_most(Some(SILENCE)).unwrap();
        helper.send(&json!({"hello":1})).unwrap();
        let (first, line) = mpsc::channel();
        thread::spawn(move || {
            let mut bytes = Vec::new();
            bridge_frame(&mut BufReader::new(output), &mut bytes).unwrap();
            first.send(bytes).unwrap();
        });
        assert_eq!(line.recv_timeout(SILENCE).unwrap(), b"{\"hello\":1}\n");
        input.write_all(b"{\"ping\":2}\n").unwrap();
        assert_eq!(helper.receive::<Value>().unwrap(), Some(json!({"ping":2})));
        drop(helper);
        bridge.join().unwrap();
        drop(input);
        drop(listener);
        assert_eq!(root.canonicalize().unwrap().parent(), Some(temp.canonicalize().unwrap().as_path()));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn complete_lines_are_unchanged() {
        let bytes = b"{\"hello\":6}\n\0\0\0\0\x03\n\0\xff{\"body\":\"one\\ntwo\"}\n";
        let mut output = Vec::new();
        copy(&bytes[..], &mut output).unwrap();
        assert_eq!(output, bytes);
    }

    #[test]
    fn incomplete_or_oversized_lines_are_never_forwarded() {
        let mut output = Vec::new();
        assert!(copy(&b"{}\n{\"id\":1}"[..], &mut output).is_err());
        assert!(copy(BufReader::new(io::repeat(b'x')), &mut output).is_err());
        for bad in [&b"\0\0\0\0\x04\nx"[..], b"\0\xff\xff\xff\xff", b"\0\0\0\0\x01x"] {
            assert!(copy(bad, &mut output).is_err());
        }
        assert_eq!(output, b"{}\n");
    }
}
