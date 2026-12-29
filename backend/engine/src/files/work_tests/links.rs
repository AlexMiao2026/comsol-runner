fn link_dir(source: &Path, link: &Path) {
    #[cfg(unix)]
    std::os::unix::fs::symlink(source, link).unwrap();
    #[cfg(windows)]
    {
        let status = std::process::Command::new("cmd")
            .args(["/d", "/c", "mklink", "/J"])
            .arg(link)
            .arg(source)
            .stdout(std::process::Stdio::null())
            .status()
            .unwrap();
        assert!(status.success());
    }
}

#[test]
fn swapping_the_destination_for_a_link_after_preparation_cannot_redirect_cleanup() {
    let mut c = Case::new();
    let out = c.root.join("out");
    let elsewhere = c.root.join("elsewhere");
    fs::create_dir(&out).unwrap();
    fs::create_dir(&elsewhere).unwrap();
    let request = Request { context: c.ctx.clone(), action: c.fetch("J1", false) };
    let prepared = prepare(resolve(&c.db, &request).unwrap()).unwrap();
    for file in fs::read_dir(&out).unwrap() {
        fs::write(elsewhere.join(file.unwrap().file_name()), "keep").unwrap();
    }
    fs::rename(&out, c.root.join("moved")).unwrap();
    link_dir(&elsewhere, &out);
    assert!(commit(&mut c.db, BY, &request, prepared).is_err());
    assert_eq!(fs::read_dir(elsewhere).unwrap().count(), 2);
    assert_eq!(c.count("SELECT count(fetched_at) FROM file"), 0);
}

#[test]
fn links_tampering_and_unsafe_destinations_never_touch_the_target() {
    let mut c = Case::new();
    let jobs = c.root.join("jobs");
    let actual = c.root.join("actual");
    fs::rename(&jobs, &actual).unwrap();
    link_dir(&actual, &jobs);
    assert!(c.run(c.clean(&["J1"], true)).is_err());
    assert!(c.run(c.fetch("J1", false)).is_err());
    #[cfg(windows)]
    fs::remove_dir(&jobs).unwrap();
    #[cfg(unix)]
    fs::remove_file(&jobs).unwrap();
    fs::rename(&actual, &jobs).unwrap();
    let mut action = c.fetch("J1", true);
    if let Action::Fetch { to, .. } = &mut action {
        *to = jobs.join("J1/logs").display().to_string();
    }
    assert!(c.run(action).is_err());
    link_dir(&jobs, &c.root.join("out"));
    assert!(c.run(c.fetch("J1", true)).is_err());
    let a = jobs.join("J1/results/a.csv");
    let other = c.root.join("outside");
    fs::hard_link(&a, &other).unwrap();
    assert!(c.run(c.clean(&["J1"], true)).is_err());
    fs::remove_file(&other).unwrap();
    fs::write(&a, "J2").unwrap();
    assert!(c.run(c.clean(&["J1"], true)).is_err());
    fs::write(&a, "J1").unwrap();
    c.db.execute("UPDATE file SET path='../results/a.csv' WHERE path='a.csv'", []).unwrap();
    assert!(c.run(c.clean(&["J1"], true)).is_err());
    assert!(a.exists());
}
