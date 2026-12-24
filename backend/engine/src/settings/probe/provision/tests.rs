use super::*;
use serde_json::json;
use std::fs;

fn bundle(version: &str, arch: &str) -> Vec<u8> {
    let digest = format!("{:x}", Sha256::digest(b"x"));
    let files = vec![json!([1, digest]); 7];
    let header = json!({"format":1,"version":version,"arch":arch,"files":files});
    format!("{header}\nxxxxxxx").into_bytes()
}

#[test]
fn reject_wrong_or_changed_packages_and_unexpected_files() -> Result<()> {
    let version = env!("CARGO_PKG_VERSION");
    let valid = bundle(version, "arm64");
    verify(&valid[..])?;
    verify(&bundle(version, "x86_64")[..])?;
    for invalid in [
        bundle("0.0.0", "arm64"),
        bundle(version, "other"),
        valid[..valid.len() - 1].to_vec(),
        [valid.as_slice(), b"x"].concat(),
        [valid[..valid.len() - 1].to_vec(), b"y".to_vec()].concat(),
        vec![b'X'; 2049],
        b"{\"path\":\"../bin\"}\nx".to_vec(),
    ] {
        assert!(verify(&invalid[..]).is_err());
    }
    let temp = tempfile::tempdir()?;
    let home = temp.path().canonicalize()?;
    let folder = home.join("helpers");
    assert!(package(&home, "lab")?.is_none());
    fs::create_dir(&folder)?;
    let file = folder.join("lab.cqh");
    let checksum = folder.join("lab.cqh.sha256");
    fs::write(&file, &valid)?;
    assert!(package(&home, "lab").is_err());
    fs::write(&checksum, b"invalid")?;
    assert!(package(&home, "lab").is_err());
    fs::write(&checksum, format!("{:x}\n", Sha256::digest(&valid)))?;
    let mut staged = package(&home, "lab")?.unwrap();
    fs::write(&file, b"replacement")?;
    let mut sent = Vec::new();
    staged.read_to_end(&mut sent)?;
    assert_eq!(sent, valid);
    assert!(package(&home, "lab").is_err());
    fs::write(&file, &valid)?;
    fs::hard_link(&file, folder.join("other"))?;
    assert!(package(&home, "lab").is_err());
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&file, folder.join("link.cqh"))?;
        assert!(package(&home, "link").is_err());
    }
    Ok(())
}

#[test]
fn setup_has_a_fixed_command_and_requires_confirmation() -> Result<()> {
    for bad in ["--", "x/..", "name@host", "lab.", "con", "COM1", "lPt8.txt", "nuL", "x;cmd", "x\n"] {
        assert!(!alias(bad));
    }
    let a = bootstrap("test-lab")?;
    let b = bootstrap("another")?;
    let args: Vec<_> = a.get_args().map(|s| s.to_str().unwrap()).collect();
    assert_eq!(a.get_args().last(), b.get_args().last());
    assert!(args.contains(&"-oStrictHostKeyChecking=yes") && args.contains(&"-oBatchMode=yes"));
    assert_eq!(args[args.len() - 2], "test-lab");
    assert!(!args.last().unwrap().contains("test-lab"));
    confirm(Some(0), b"helper-ready\n")?;
    assert!(confirm(Some(0), b"helper-ready\ntrailing").is_err());
    for status in [None, Some(1), Some(40), Some(41), Some(42), Some(43), Some(44), Some(255)] {
        let message = confirm(status, b"sensitive detail").unwrap_err().to_string();
        assert!(!message.contains("sensitive") && message.len() < 160);
    }
    Ok(())
}
