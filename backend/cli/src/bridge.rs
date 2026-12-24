//! An SSH session carries just the helper's messages. It never owns the helper process.

use comsolq_shared::connection::{Connection, bridge_line, home};
use std::io::{self, BufRead, BufReader, Write};
use std::path::Path;
use std::process::ExitCode;
use std::sync::mpsc;
use std::thread;

pub fn run(arguments: &[String]) -> ExitCode {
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
    while bridge_line(&mut input, &mut line)? {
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
            bridge_line(&mut BufReader::new(output), &mut bytes).unwrap();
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
        let bytes = b"{\"hello\":5}\n{\"body\":\"one\\ntwo\"}\n";
        let mut output = Vec::new();
        copy(&bytes[..], &mut output).unwrap();
        assert_eq!(output, bytes);
    }

    #[test]
    fn incomplete_or_oversized_lines_are_never_forwarded() {
        let mut output = Vec::new();
        assert!(copy(&b"{}\n{\"id\":1}"[..], &mut output).is_err());
        assert!(copy(BufReader::new(io::repeat(b'x')), &mut output).is_err());
        assert_eq!(output, b"{}\n");
    }
}
