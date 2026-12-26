use super::*;
use std::fs;
use std::path::PathBuf;

fn folder() -> (tempfile::TempDir, PathBuf) {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    (temp, root)
}

fn pair(transfers: &Transfers) -> (Peer, Peer) {
    let server = transfers.clone();
    Peer::pair(|_, _, _| Err("Unexpected reply.".into()), move |_, method, body| server.handle(method, body))
}

fn entry(name: &str, bytes: &[u8]) -> Entry {
    Entry { path: name.into(), bytes: bytes.len() as u64, sha256: format!("{:x}", Sha256::digest(bytes)) }
}

#[test]
fn snapshot_is_independent_and_never_overwrites_an_existing_file() {
    let (_temp, root) = folder();
    let input = root.join("model.mph");
    let target = root.join("copy.mph");
    fs::write(&input, b"first").unwrap();
    copy_stable(&input, &target).unwrap();
    fs::write(&input, b"second").unwrap();
    assert_eq!(copy_stable(&input, &target).unwrap_err().kind(), io::ErrorKind::AlreadyExists);
    assert_eq!(fs::read(&target).unwrap(), b"first");
}

#[test]
fn stable_read_limits_growth_and_rejects_a_replacement_with_the_same_size_and_time() {
    let (_temp, root) = folder();
    let input = root.join("runs.csv");
    fs::write(&input, b"1").unwrap();
    let mut bytes = Vec::new();
    let result = manifest::read_stable(&input, "runs.csv", |source| {
        fs::write(&input, b"1\n2")?;
        io::copy(source, &mut bytes)
    });
    assert_eq!(bytes, b"1");
    assert!(result.unwrap_err().to_string().contains("changed"));

    let modified = input.metadata().unwrap().modified().unwrap();
    let result = manifest::read_stable(&input, "runs.csv", |source| {
        fs::rename(&input, root.join("old.csv"))?;
        fs::write(&input, b"3\n4")?;
        fs::File::options().write(true).open(&input)?.set_modified(modified)?;
        io::copy(source, &mut io::sink())
    });
    assert!(result.unwrap_err().to_string().contains("changed"));
}

#[test]
fn checks_names_before_access_on_either_system() {
    for path in [
        "",
        ".",
        "..",
        "/root",
        "D:/root",
        r"a\b",
        "a/../b",
        "a//b",
        "a/./b",
        "a/",
        "a:b",
        "a\nb",
        "old. ",
        "LPT1.csv",
        "com².txt",
        "con .log",
        "a/NUL",
        "aux",
        "a/<b>",
        "a/*",
        ".ssh/config",
        ".git/config",
        "engine.sock",
        "job.json",
        ".process.json",
        "other/.exports.json",
        "x/runner.db",
    ] {
        assert!(validate(&vec![entry(path, b"")]).is_err(), "{path}");
    }
    for (a, b) in [("a", "a"), ("a", "A"), ("a/b", "A/c"), ("A", "a/b"), ("a/b", "a"), ("é", "e\u{301}")] {
        assert!(validate(&vec![entry(a, b""), entry(b, b"")]).is_err(), "{a}, {b}");
    }
    let mut invalid = entry("bad", b"");
    invalid.sha256 = "z".repeat(64);
    assert!(validate(&vec![invalid]).is_err());
    assert!(
        validate(&vec![entry("other/J3.1/attempt-1/.exports.json", b""), entry("logs/J3.1/usage.csv", b"")]).is_ok()
    );
}

#[test]
fn push_and_pull_stream_multiple_files_and_leave_originals() {
    let (_temp, root) = folder();
    fs::create_dir(root.join("original")).unwrap();
    let data = vec![91; CHUNK as usize * 2 + 17];
    fs::write(root.join("original").join("fan-noise.mph"), &data).unwrap();
    fs::write(root.join("empty"), []).unwrap();
    let files = manifest(&root, vec!["original/fan-noise.mph".into(), "empty".into()]).unwrap();
    assert_eq!(files, [entry("original/fan-noise.mph", &data), entry("empty", b"")]);
    let server = Transfers::default();
    let (peer, _remote) = pair(&server);
    let uploaded = root.join("uploaded");
    let received = root.join("received");
    let ticket = server.incoming(&uploaded, files.clone()).unwrap();
    push(&peer, &ticket, &root, &files).unwrap();
    push(&peer, &ticket, &root, &files).unwrap();
    server.revoke(&ticket);
    assert!(push(&peer, &ticket, &root, &files).is_err());
    let ticket = server.outgoing(&uploaded, files.clone()).unwrap();
    pull(&peer, &ticket, &received, &files).unwrap();
    assert!(pull(&peer, &ticket, &received, &files).is_err());
    for dir in [&root, &uploaded, &received] {
        verify(dir, &files).unwrap();
    }
}

#[test]
fn short_files_share_a_bounded_request_and_still_verify_individually() {
    let (_temp, root) = folder();
    let names: Vec<_> = (0..70).map(|i| format!("{i}.csv")).collect();
    for name in &names {
        fs::write(root.join(name), name).unwrap();
    }
    let files = manifest(&root, names).unwrap();
    let (parts, next) = blocks(&files, Cursor::default()).unwrap();
    assert_eq!((parts.len(), next.index), (32, 32));
    let server = Transfers::default();
    let (peer, _remote) = pair(&server);
    let ticket = server.outgoing(&root, files.clone()).unwrap();
    let received = root.join("received");
    pull(&peer, &ticket, &received, &files).unwrap();
    verify(&received, &files).unwrap();
}

#[test]
fn interrupted_push_resumes_at_the_last_complete_block() {
    let (_temp, root) = folder();
    let path = root.join("J4");
    let bytes = vec![7; CHUNK as usize + 1];
    fs::write(root.join("file"), &bytes).unwrap();
    let files = vec![entry("file", &bytes)];
    let server = Transfers::default();
    let token = server.incoming(&path, files.clone()).unwrap();
    let (peer, _remote) = pair(&server);
    let block = json!({
        "token": token, "digest": digest(&files).unwrap(), "cursor": Cursor::default(),
        "data": BASE64_STANDARD.encode(&bytes[..CHUNK as usize])
    });
    peer.call("transfer.write", block.clone(), TIMEOUT).unwrap();
    peer.close();
    assert!(!path.exists());
    let (peer, _remote) = pair(&server);
    assert!(peer.call("transfer.write", block, TIMEOUT).is_err());
    push(&peer, &token, &root, &files).unwrap();
    verify(&path, &files).unwrap();
}

#[test]
fn rechecks_earlier_blocks_before_publishing() {
    let (_temp, root) = folder();
    let destination = root.join("out");
    let mut stage = Stage::new(&destination).unwrap();
    let bytes = vec![7; CHUNK as usize + 1];
    let files = vec![entry("data", &bytes)];
    assert!(stage.write(&files, Cursor::default(), &bytes).is_err());
    stage.write(&files, Cursor::default(), &bytes[..CHUNK as usize]).unwrap();
    let scratch = fs::read_dir(&root).unwrap().next().unwrap().unwrap().path();
    {
        use std::io::Write;
        fs::OpenOptions::new().write(true).open(scratch.join("data")).unwrap().write_all(b"x").unwrap();
    }
    assert!(stage.write(&files, stage.cursor, &[7]).is_err());
    assert!(stage.commit(&files).is_err());
    assert!(!destination.exists());
}

#[test]
fn refuses_unregistered_files_directions_and_changes_to_the_manifest() {
    let (_temp, root) = folder();
    fs::write(root.join("a"), b"a").unwrap();
    fs::write(root.join("b"), b"b").unwrap();
    let files = vec![entry("a", b"a")];
    let server = Transfers::default();
    let token = server.outgoing(&root, files.clone()).unwrap();
    let digest = digest(&files).unwrap();
    let cursor = Cursor::default();
    for body in [
        json!({"token": token, "digest": digest, "cursor": cursor, "path": "b"}),
        json!({"token": token, "digest": digest, "cursor": {"index": 1, "offset": 0}}),
        json!({"token": token, "digest": digest, "cursor": {"index": 0, "offset": 1}}),
        json!({"token": "unknown", "digest": digest, "cursor": cursor}),
    ] {
        assert!(server.handle("transfer.read", body).is_err());
    }
    let (peer, _remote) = pair(&server);
    assert!(push(&peer, &token, &root, &files).is_err());
    assert!(pull(&peer, &token, &root.join("out"), &vec![entry("b", b"b")]).is_err());
    fs::rename(root.join("b"), root.join("a")).unwrap();
    assert!(server.handle("transfer.read", json!({"token": token, "digest": digest, "cursor": cursor})).is_err());
}

#[test]
fn wrong_checksum_cannot_publish_a_partial_folder_in_either_direction() {
    let (_temp, root) = folder();
    fs::write(root.join("a"), b"a").unwrap();
    fs::write(root.join("b"), b"b").unwrap();
    let files = vec![entry("a", b"a"), entry("b", b"c")];
    let destination = root.join("out");
    let server = Transfers::default();
    let (peer, _remote) = pair(&server);
    let ticket = server.incoming(&destination, files.clone()).unwrap();
    assert!(push(&peer, &ticket, &root, &files).unwrap_err().contains("checksum"));
    server.revoke(&ticket);
    let ticket = server.outgoing(&root, files.clone()).unwrap();
    assert!(pull(&peer, &ticket, &destination, &files).unwrap_err().contains("checksum"));
    assert!(!destination.exists());
    assert_eq!(fs::read_dir(&root).unwrap().count(), 2);
}

#[test]
fn commit_cannot_overwrite_even_a_new_empty_folder() {
    let (_temp, root) = folder();
    let destination = root.join("out");
    let files = vec![entry("table.csv", b"1")];
    let mut stage = Stage::new(&destination).unwrap();
    assert!(stage.commit(&files).is_err());
    assert!(stage.write(&files, Cursor::default(), b"12").is_err());
    stage.write(&files, Cursor::default(), b"1").unwrap();
    fs::create_dir(&destination).unwrap();
    assert!(stage.commit(&files).is_err());
    drop(stage);
    assert_eq!(fs::read_dir(&destination).unwrap().count(), 0);
    assert_eq!(fs::read_dir(&root).unwrap().count(), 1);
    assert!(Stage::new(&destination).is_err());
}

#[cfg(windows)]
#[test]
fn commit_waits_for_a_reader_of_a_staged_input() {
    use std::os::windows::fs::OpenOptionsExt;

    let (_temp, root) = folder();
    let destination = root.join("received");
    let files = vec![entry("input/Fan.java", b"1")];
    let mut stage = Stage::new(&destination).unwrap();
    stage.write(&files, Cursor::default(), b"1").unwrap();
    let scratch = fs::read_dir(&root).unwrap().next().unwrap().unwrap().path();
    let reader = fs::File::options()
        .read(true)
        .share_mode(windows_sys::Win32::Storage::FileSystem::FILE_SHARE_READ)
        .open(scratch.join("input/Fan.java"))
        .unwrap();
    let release = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(30));
        drop(reader);
    });
    stage.commit(&files).unwrap();
    release.join().unwrap();
    verify(&destination, &files).unwrap();
    assert!(!scratch.exists());
}

#[test]
fn abort_does_not_remove_replaced_or_unlisted_files() {
    let (_temp, root) = folder();
    let files = vec![entry("a", b"1")];
    let mut stage = Stage::new(&root.join("out")).unwrap();
    stage.write(&files, Cursor::default(), b"1").unwrap();
    let scratch = fs::read_dir(&root).unwrap().next().unwrap().unwrap().path();
    fs::write(scratch.join("extra"), b"extra").unwrap();
    assert!(stage.commit(&files).is_err());
    fs::rename(scratch.join("a"), root.join("saved")).unwrap();
    fs::write(scratch.join("a"), b"another").unwrap();
    drop(stage);
    assert_eq!(fs::read(scratch.join("extra")).unwrap(), b"extra");
    assert_eq!(fs::read(scratch.join("a")).unwrap(), b"another");
}

#[test]
fn links_and_nonlocal_roots_are_rejected() {
    let (_temp, root) = folder();
    let file = root.join("a");
    fs::write(&file, b"a").unwrap();
    fs::hard_link(&file, root.join("alias")).unwrap();
    assert!(manifest(&root, vec!["a".into()]).is_err());
    assert!(Stage::new(Path::new("relative")).is_err());
    // Joining ".." to a verbatim Windows path would remove the last component.
    let parent = format!("{}{}..", root.display(), std::path::MAIN_SEPARATOR);
    assert!(manifest(Path::new(&parent), vec![]).is_err());
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&root, root.join("link")).unwrap();
        assert!(manifest(&root.join("link"), vec![]).is_err());
        assert!(Stage::new(&root.join("link").join("out")).is_err());
    }
}
