//! The database file. Its tables and the reasons for them are in `backend/engine/database/`.

use super::{Result, log::Log, now, seconds};
use comsolq_shared::{queue::Priority, words};
use rusqlite::{Connection, OpenFlags};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::Duration;

const SCHEMA: &str = include_str!("../../database/schema.sql");
const VERSION: i64 = 14;
const UPGRADE: &str = "-- Upgrade from version 1";
const FROM_TWO: &str = "-- Upgrade from version 2";
const FROM_THREE: &str = "-- Upgrade from version 3";
const FROM_FOUR: &str = "-- Upgrade from version 4";
const FROM_FIVE: &str = "-- Upgrade from version 5";
const FROM_SIX: &str = "-- Upgrade from version 6";
const FROM_SEVEN: &str = "-- Upgrade from version 7";
const FROM_EIGHT: &str = "-- Upgrade from version 8";
const FROM_NINE: &str = "-- Upgrade from version 9";
const FROM_TEN: &str = "-- Upgrade from version 10";
const FROM_ELEVEN: &str = "-- Upgrade from version 11";
const FROM_TWELVE: &str = "-- Upgrade from version 12";
const FROM_THIRTEEN: &str = "-- Upgrade from version 13";
const KEEP: usize = 7;

pub fn priority_code(priority: Priority) -> u8 {
    match priority {
        Priority::Cutoff => 0,
        Priority::High => 1,
        Priority::Medium => 2,
        Priority::Low => 3,
    }
}

pub fn priority(row: &rusqlite::Row) -> rusqlite::Result<Priority> {
    match row.get::<_, i64>("priority")? {
        0 => Ok(Priority::Cutoff),
        1 => Ok(Priority::High),
        2 => Ok(Priority::Medium),
        3 => Ok(Priority::Low),
        code => Err(rusqlite::Error::IntegralValueOutOfRange(row.as_ref().column_index("priority")?, code)),
    }
}

pub fn open(home: &Path) -> Result<Connection> {
    let mut db = Connection::open(home.join("runner.db"))?;
    db.pragma_update(None, "journal_mode", "WAL")?;
    prepare(&mut db, home)?;
    Ok(db)
}

fn prepare(db: &mut Connection, home: &Path) -> Result<()> {
    db.pragma_update(None, "synchronous", "FULL")?;
    db.pragma_update(None, "foreign_keys", true)?;
    migrate(db, home)?;
    // Use the original endpoints even after one of the runs has started or finished.
    db.execute_batch(
        "CREATE TEMP TABLE live_mesh(fingerprint TEXT PRIMARY KEY) STRICT;
         CREATE TEMP VIEW completed_peaks AS
         SELECT a.* FROM attempt a JOIN job j ON j.id=a.job_id
         WHERE j.state='done' AND a.purpose='solve' AND a.requeued_why IS NULL AND a.cutoff_id IS NULL
           AND a.ended_at IS NOT NULL AND a.ended_at-a.started_at-a.frozen_s*1000 >= 1000
           AND a.stage='check' AND a.percent=100 AND a.peak_memory_mb>0
           AND (a.exit_code IS NULL OR a.exit_code=0)
           AND (a.steps_total IS NULL OR a.steps_done>=a.steps_total)
           AND (j.python IS NULL OR (a.exit_code=0 AND a.cpu_seconds>=2))
           AND NOT EXISTS (SELECT 1 FROM attempt newer WHERE newer.job_id=j.id AND newer.number>a.number);
         CREATE TEMP VIEW mesh_endpoints AS
         WITH live AS (SELECT DISTINCT submission_id FROM job WHERE ended_at IS NULL),
          ends AS (SELECT j.submission_id,j.script,min(j.run) lo,max(j.run) hi
             FROM live l JOIN job j ON j.submission_id=l.submission_id GROUP BY j.submission_id,j.script)
         SELECT j.id FROM ends e JOIN job j ON j.submission_id=e.submission_id
           AND j.script=e.script AND j.run IN (e.lo,e.hi)",
    )?;
    Ok(())
}

fn migrate(db: &mut Connection, home: &Path) -> Result<()> {
    let sql = match db.pragma_query_value(None, "user_version", |row| row.get(0))? {
        VERSION => return Ok(()),
        0 => SCHEMA,
        old @ 1..=13 => {
            let folder = backups(home)?;
            snapshot(db, &folder, &format!("version-{old}-{}.db", now()))?;
            let marker = match old {
                1 => UPGRADE,
                2 => FROM_TWO,
                3 => FROM_THREE,
                4 => FROM_FOUR,
                5 => FROM_FIVE,
                6 => FROM_SIX,
                7 => FROM_SEVEN,
                8 => FROM_EIGHT,
                9 => FROM_NINE,
                10 => FROM_TEN,
                11 => FROM_ELEVEN,
                12 => FROM_TWELVE,
                _ => FROM_THIRTEEN,
            };
            SCHEMA.split_once(marker).expect("schema includes each migration").1
        }
        other => return Err(format!("runner.db has version {other}, and this engine knows version {VERSION}").into()),
    };
    let tx = db.transaction()?;
    tx.execute_batch(sql)?;
    if tx.prepare("PRAGMA foreign_key_check")?.exists([])? {
        return Err("The database update found a missing reference.".into());
    }
    if tx.pragma_query_value(None, "user_version", |row| row.get::<_, i64>(0))? != VERSION {
        return Err("The database update did not reach the expected version.".into());
    }
    Ok(tx.commit()?)
}

fn backups(home: &Path) -> Result<PathBuf> {
    let folder = home.join("backup");
    fs::create_dir_all(&folder)?;
    let info = folder.symlink_metadata()?;
    if !info.is_dir() {
        return Err("The backup folder must be a local directory.".into());
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
        if info.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Err("The backup folder must not be a link.".into());
        }
    }
    Ok(folder)
}

/// The copy includes committed writes still in the WAL. Only a checked, flushed copy gets its final name.
fn snapshot(db: &Connection, folder: &Path, name: &str) -> Result<()> {
    let temp = tempfile::Builder::new().prefix(".copy-").tempfile_in(folder)?;
    db.execute("VACUUM INTO ?", [temp.path().to_str().ok_or("Invalid backup path.")?])?;
    let copy = Connection::open_with_flags(temp.path(), OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let integrity: String = copy.query_row("PRAGMA quick_check", [], |row| row.get(0))?;
    if integrity != "ok" {
        return Err(format!("The database copy failed its check. {integrity}").into());
    }
    drop(copy);
    temp.as_file().sync_all()?;
    temp.persist_noclobber(folder.join(name))?;
    #[cfg(unix)]
    fs::File::open(folder)?.sync_all()?;
    Ok(())
}

fn daily(home: &Path, date: &str) -> Result<()> {
    let folder = backups(home)?;
    let name = format!("runner-{date}.db");
    let path = folder.join(&name);
    if !path.try_exists()? {
        let db = Connection::open_with_flags(home.join("runner.db"), OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        snapshot(&db, &folder, &name)?;
    } else if !path.symlink_metadata()?.is_file() {
        return Err(format!("Cannot save a database copy at {}.", path.display()).into());
    }

    let mut copies = Vec::new();
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let file = entry.file_name();
        let Some(day) = file.to_str().and_then(|s| s.strip_prefix("runner-")).and_then(|s| s.strip_suffix(".db"))
        else {
            continue;
        };
        if day.len() == 10
            && day <= date
            && day.bytes().enumerate().all(|(i, b)| if matches!(i, 4 | 7) { b == b'-' } else { b.is_ascii_digit() })
            && entry.file_type()?.is_file()
        {
            copies.push(entry.path());
        }
    }
    copies.sort_unstable();
    for old in copies.into_iter().rev().skip(KEEP) {
        fs::remove_file(old)?;
    }
    Ok(())
}

/// A reader of its own keeps copying off the queue's thread. Recheck local time after sleep or a clock change.
pub fn maintain(home: &Path, log: &Log, quit: Receiver<()>) {
    let mut saved = String::new();
    loop {
        let date = words::stamp(seconds(now()))[..10].to_owned();
        if saved != date {
            match daily(home, &date) {
                Ok(()) => saved = date,
                Err(error) => log.write(&format!("Daily database copy failed. {error}")),
            }
        }
        if !matches!(quit.recv_timeout(Duration::from_secs(900)), Err(RecvTimeoutError::Timeout)) {
            break;
        }
    }
}

#[cfg(test)]
pub fn for_test() -> Connection {
    let mut db = Connection::open_in_memory().unwrap();
    prepare(&mut db, Path::new("")).unwrap();
    db
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_thirteen_counts_resource_retries_but_not_interruptions() -> Result<()> {
        let home = tempfile::tempdir()?;
        let db = Connection::open(home.path().join("runner.db"))?;
        db.execute_batch(SCHEMA.split_once(FROM_THIRTEEN).unwrap().0)?;
        crate::shared::example::fill(&db);
        db.execute_batch(
            "UPDATE attempt SET requeued_why='out of memory' WHERE id=1;
                          UPDATE attempt SET requeued_why='restart' WHERE id=2",
        )?;
        drop(db);
        let db = open(home.path())?;
        let queue = crate::queue::read(&db)?;
        assert!(queue.jobs.iter().all(|j| j.retries == 1));
        assert_eq!(queue.jobs.iter().find(|j| j.id == "J1").unwrap().retries_used, 1);
        assert_eq!(queue.jobs.iter().find(|j| j.id == "J2.1").unwrap().retries_used, 0);
        Ok(())
    }

    #[test]
    fn version_twelve_copies_the_old_preference_once() -> Result<()> {
        let home = tempfile::tempdir()?;
        let db = Connection::open(home.path().join("runner.db"))?;
        db.execute_batch(SCHEMA.split_once(FROM_TWELVE).unwrap().0)?;
        crate::shared::example::fill(&db);
        db.execute("INSERT INTO setting VALUES ('recording',?)", [r#"{"enabled":false,"interval":10}"#])?;
        drop(db);
        let db = open(home.path())?;
        let read = |db: &Connection| {
            db.query_row("SELECT recording_enabled,recording_interval FROM machine WHERE id='win'", [], |r| {
                Ok((r.get::<_, bool>(0)?, r.get::<_, u8>(1)?))
            })
        };
        assert_eq!(read(&db)?, (false, 10));
        assert!(!db.prepare("SELECT 1 FROM setting WHERE name='recording'")?.exists([])?);
        db.execute("UPDATE machine SET recording_enabled=1,recording_interval=2", [])?;
        drop(db);
        assert_eq!(read(&open(home.path())?)?, (true, 2));
        Ok(())
    }

    #[test]
    fn version_eleven_keeps_ram_budgets_and_adds_a_separate_stop_threshold() -> Result<()> {
        let home = tempfile::tempdir()?;
        let db = Connection::open(home.path().join("runner.db"))?;
        db.execute_batch(SCHEMA.split_once(FROM_ELEVEN).unwrap().0)?;
        crate::shared::example::fill(&db);
        drop(db);
        let db = open(home.path())?;
        let saved: (u32, u32) =
            db.query_row("SELECT memory_limit_mb,memory_stop_percent FROM machine WHERE id='win'", [], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })?;
        assert_eq!(saved, (53248, comsolq_shared::settings::Thresholds::default().memory_stop_percent));
        assert_eq!(version(&db), VERSION);
        Ok(())
    }

    #[test]
    fn version_ten_preserves_old_bookings_and_never_infers_missing_metrics() -> Result<()> {
        let home = tempfile::tempdir()?;
        let db = Connection::open(home.path().join("runner.db"))?;
        db.execute_batch(SCHEMA.split_once(FROM_TEN).unwrap().0)?;
        crate::shared::example::fill(&db);
        db.execute("UPDATE attempt SET memory_mb=9216,request_ram_mb=6675,peak_memory_mb=1739,peak_reserved_mb=6675 WHERE id=2",[])?;
        drop(db);
        let db = open(home.path())?;
        assert!(db.query_row(
            "SELECT memory_mb=9216 AND request_ram_mb=6675 AND peak_memory_mb=1739
             AND peak_reserved_mb=6675 AND initial_memory_mb IS NULL AND commit_cap_mb IS NULL
             FROM attempt WHERE id=2",
            [],
            |r| r.get::<_, bool>(0)
        )?);
        assert_eq!(db.query_row("SELECT count(*) FROM attempt WHERE ended_at IS NULL", [], |r| r.get::<_, u32>(0))?, 1);
        Ok(())
    }

    fn version_one(home: &Path) -> Connection {
        let db = Connection::open(home.join("runner.db")).unwrap();
        db.execute_batch(SCHEMA.split_once(UPGRADE).unwrap().0).unwrap();
        db.execute_batch("PRAGMA user_version = 1; INSERT INTO setting VALUES ('queue_paused_by', 'owner');").unwrap();
        db
    }

    fn version(db: &Connection) -> i64 {
        db.pragma_query_value(None, "user_version", |row| row.get(0)).unwrap()
    }

    #[test]
    fn migration_keeps_the_old_queue_and_makes_one_backup() {
        let home = tempfile::tempdir().unwrap();
        drop(version_one(home.path()));
        for _ in 0..2 {
            let db = open(home.path()).unwrap();
            assert_eq!(version(&db), VERSION);
            assert_eq!(crate::queue::paused_by(&db).unwrap().as_deref(), Some("owner"));
            for table in ["submission_source", "job_input", "run_control", "mesh"] {
                let count: u32 = db.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0)).unwrap();
                assert_eq!(count, 0);
            }
        }
        let mut copies = fs::read_dir(home.path().join("backup")).unwrap();
        let backup = Connection::open(copies.next().unwrap().unwrap().path()).unwrap();
        assert_eq!(version(&backup), 1);
        assert_eq!(crate::queue::paused_by(&backup).unwrap().as_deref(), Some("owner"));
        assert!(copies.next().is_none());
    }

    #[test]
    fn version_two_is_saved_before_its_trigger_is_replaced() {
        let home = tempfile::tempdir().unwrap();
        let db = Connection::open(home.path().join("runner.db")).unwrap();
        db.execute_batch(SCHEMA.split_once(FROM_TWO).unwrap().0).unwrap();
        db.execute_batch("PRAGMA user_version=2; INSERT INTO setting VALUES ('queue_paused_by', 'owner');").unwrap();
        drop(db);
        let db = open(home.path()).unwrap();
        assert_eq!(version(&db), VERSION);
        let trigger: String =
            db.query_row("SELECT sql FROM sqlite_schema WHERE name='job_state_order'", [], |row| row.get(0)).unwrap();
        assert!(trigger.contains("waiting failed"));
        let file = fs::read_dir(backups(home.path()).unwrap()).unwrap().next().unwrap().unwrap().path();
        let old = Connection::open(file).unwrap();
        assert_eq!(version(&old), 2);
        assert_eq!(crate::queue::paused_by(&old).unwrap().as_deref(), Some("owner"));
    }

    #[test]
    fn version_three_gets_an_empty_mesh_cache_and_a_backup() {
        let home = tempfile::tempdir().unwrap();
        let db = Connection::open(home.path().join("runner.db")).unwrap();
        db.execute_batch(SCHEMA.split_once(FROM_THREE).unwrap().0).unwrap();
        drop(db);
        let db = open(home.path()).unwrap();
        assert_eq!(version(&db), VERSION);
        assert_eq!(db.query_row("SELECT count(*) FROM mesh", [], |r| r.get::<_, i32>(0)).unwrap(), 0);
        assert!(db.execute("INSERT INTO mesh VALUES ('example',0)", []).is_err());
        let file = fs::read_dir(backups(home.path()).unwrap()).unwrap().next().unwrap().unwrap().path();
        let old = Connection::open(file).unwrap();
        assert_eq!(version(&old), 3);
        assert!(old.prepare("SELECT * FROM mesh").is_err());
    }

    #[test]
    fn version_four_indexes_existing_ends_and_keeps_imports_after_restart() -> Result<()> {
        use crate::queue::timeline;
        use crate::shared::{example, history::By};
        let home = tempfile::tempdir()?;
        let db = Connection::open(home.path().join("runner.db"))?;
        db.execute_batch(SCHEMA.split_once(FROM_FOUR).unwrap().0)?;
        example::fill(&db);
        db.execute_batch("UPDATE job SET latest=0 WHERE id='J1'; INSERT INTO setting VALUES ('replay','1')")?;
        drop(db);
        let mut db = open(home.path())?;
        assert_eq!(version(&db), VERSION);
        let mut exported = timeline::page(&db, 0)?;
        assert_eq!(exported.total, 2);
        assert_eq!(exported.runs[1].id, "J1");
        for run in &mut exported.runs {
            assert!(run.replay);
            run.replay = false;
        }
        let owner = By { who: "owner", command: None };
        let (_, page) = timeline::import(&mut db, owner, "Other".into(), exported.clone())?;
        let page = page.unwrap();
        assert_eq!(page.total, 4);
        assert!(page.runs.iter().all(|run| run.source.is_empty() == run.replay));
        drop(db);
        let mut db = open(home.path())?;
        assert_eq!(timeline::page(&db, 0)?, page);
        assert!(timeline::import(&mut db, owner, "Other".into(), exported)?.1.is_none());
        assert_eq!(timeline::page(&db, 0)?, page);
        let file = fs::read_dir(backups(home.path())?)?.next().unwrap()?.path();
        let old = Connection::open(file)?;
        assert_eq!(version(&old), 4);
        assert!(old.prepare("SELECT * FROM timeline").is_err());
        Ok(())
    }

    #[test]
    fn version_five_preserves_priority_history_and_dependents() -> Result<()> {
        use crate::queue::timeline;
        use crate::shared::example;
        let home = tempfile::tempdir()?;
        let db = Connection::open(home.path().join("runner.db"))?;
        db.execute_batch(SCHEMA.split_once(FROM_FIVE).unwrap().0)?;
        example::fill(&db);
        db.execute_batch(
            "UPDATE job SET priority=1 WHERE id='J1';
             UPDATE job SET priority=3 WHERE id='J2.2';
             INSERT INTO run_control(attempt_id,group_name,folder) VALUES (3,'process','run');
             INSERT INTO job_input(job_id,class,java_io,patterns) VALUES ('J2.2','Clip.class',0,'[]');
             INSERT INTO step VALUES (3,1,60000,10,NULL);
             INSERT INTO timeline VALUES ('Other','J1',91000,
             '{\"source\":\"Other\",\"id\":\"J1\",\"name\":\"Blade modes\",\"project\":\"fan-noise\",
               \"machine\":\"win\",\"machineName\":\"Windows\",\"cores\":8,\"startMs\":30000,
               \"endMs\":91000,\"state\":\"done\",\"replay\":true}');",
        )?;
        assert!(db.execute("UPDATE job SET priority=0", []).is_err());
        let counts = |db: &Connection| -> rusqlite::Result<Vec<i64>> {
            ["job", "attempt", "file", "step", "warning", "run_control", "job_input", "timeline"]
                .map(|table| db.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0)))
                .into_iter()
                .collect()
        };
        let original = counts(&db)?;
        drop(db);
        let db = open(home.path())?;
        let records = timeline::page(&db, 0)?;
        assert_eq!(
            records.runs.iter().map(|r| r.priority).collect::<Vec<_>>(),
            [Some(Priority::Medium), None, Some(Priority::High)]
        );
        assert_eq!(counts(&db)?, original);
        assert_eq!(db.query_row("SELECT priority FROM job WHERE id='J2.2'", [], priority)?, Priority::Low);
        db.execute("UPDATE job SET priority=0 WHERE id='J2.3'", [])?;
        assert_eq!(db.query_row("SELECT priority FROM job WHERE id='J2.3'", [], priority)?, Priority::Cutoff);
        assert!(db.execute("UPDATE job SET priority=4", []).is_err());
        db.execute("UPDATE job SET state='stopped',ended_at=123456 WHERE id='J2.3'", [])?;
        assert_eq!(timeline::page(&db, 0)?.runs[0].priority, Some(Priority::Cutoff));
        assert!(!db.prepare("PRAGMA foreign_key_check")?.exists([])?);
        drop(db);
        assert_eq!(timeline::page(&open(home.path())?, 0)?.total, 4);
        let backup = Connection::open(fs::read_dir(backups(home.path())?)?.next().unwrap()?.path())?;
        assert_eq!(version(&backup), 5);
        Ok(())
    }

    #[test]
    fn telemetry_migration_keeps_the_queue_and_backs_up_version_six() -> Result<()> {
        let home = tempfile::tempdir()?;
        let db = Connection::open(home.path().join("runner.db"))?;
        db.execute_batch(SCHEMA.split_once(FROM_SIX).unwrap().0)?;
        crate::shared::example::fill(&db);
        drop(db);
        let db = open(home.path())?;
        assert_eq!(version(&db), VERSION);
        assert_eq!(db.query_row("SELECT count(*) FROM job", [], |r| r.get::<_, u32>(0))?, 4);
        db.execute("INSERT INTO memory_sample VALUES (1000,'win',100,1000,0)", [])?;
        assert!(db.execute("INSERT INTO memory_sample VALUES (3000,'win',2000,1000,0)", []).is_err());
        let backup = Connection::open(fs::read_dir(backups(home.path())?)?.next().unwrap()?.path())?;
        assert_eq!(version(&backup), 6);
        assert!(backup.prepare("SELECT * FROM memory_sample").is_err());
        Ok(())
    }

    #[test]
    fn watch_log_migration_preserves_version_seven_jobs_and_samples() -> Result<()> {
        let home = tempfile::tempdir()?;
        let db = Connection::open(home.path().join("runner.db"))?;
        db.execute_batch(SCHEMA.split_once(FROM_SEVEN).unwrap().0)?;
        crate::shared::example::fill(&db);
        db.execute("INSERT INTO memory_sample VALUES (1000,'win',100,1000,0)", [])?;
        drop(db);
        let db = open(home.path())?;
        assert_eq!(version(&db), VERSION);
        assert_eq!(db.query_row("SELECT count(*) FROM job", [], |r| r.get::<_, u32>(0))?, 4);
        assert_eq!(db.query_row("SELECT used_mb FROM memory_sample", [], |r| r.get::<_, u32>(0))?, 100);
        assert!(!db.prepare("SELECT * FROM watch_event")?.exists([])?);
        let backup = Connection::open(fs::read_dir(backups(home.path())?)?.next().unwrap()?.path())?;
        assert_eq!(version(&backup), 7);
        Ok(())
    }

    #[test]
    fn failed_version_six_migration_restores_the_old_priority_check_and_all_rows() -> Result<()> {
        let home = tempfile::tempdir()?;
        let path = home.path().join("runner.db");
        let db = Connection::open(&path)?;
        db.execute_batch(SCHEMA.split_once(FROM_FIVE).unwrap().0)?;
        crate::shared::example::fill(&db);
        db.execute_batch("UPDATE job SET priority=3 WHERE id='J1'; CREATE VIEW cutoff_holds AS SELECT 1")?;
        drop(db);
        assert!(open(home.path()).is_err());
        let db = Connection::open(path)?;
        assert_eq!(version(&db), 5);
        assert_eq!(db.query_row("SELECT priority FROM job WHERE id='J1'", [], priority)?, Priority::Low);
        assert!(db.execute("UPDATE job SET priority=0", []).is_err());
        assert!(db.prepare("SELECT cutoff_id FROM attempt").is_err());
        assert_eq!(db.query_row("SELECT count(*) FROM attempt", [], |r| r.get::<_, u32>(0))?, 3);
        assert_eq!(db.query_row("SELECT count(*) FROM timeline", [], |r| r.get::<_, u32>(0))?, 2);
        Ok(())
    }

    #[test]
    fn version_eight_keeps_jobs_attempts_and_paths_without_assigning_experiments() -> Result<()> {
        let home = tempfile::tempdir()?;
        let db = Connection::open(home.path().join("runner.db"))?;
        db.execute_batch(SCHEMA.split_once(FROM_EIGHT).unwrap().0)?;
        crate::shared::example::fill(&db);
        type Job = (String, String, String, Option<i64>);
        let rows = |db: &Connection| -> rusqlite::Result<Vec<Job>> {
            db.prepare(
                "SELECT j.id,j.state,s.folder,a.id FROM job j JOIN submission s ON s.id=j.submission_id
                 LEFT JOIN attempt a ON a.job_id=j.id ORDER BY j.id",
            )?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
            .collect()
        };
        let old = rows(&db)?;
        drop(db);
        let db = open(home.path())?;
        assert_eq!(rows(&db)?, old);
        assert_eq!(version(&db), VERSION);
        assert!(!db.prepare("SELECT 1 FROM job WHERE experiment_id IS NOT NULL OR dedup_scope<>''")?.exists([])?);
        assert!(!db.prepare("SELECT 1 FROM attempt WHERE machine_code IS NOT NULL")?.exists([])?);
        assert_eq!(db.query_row("SELECT code FROM machine WHERE id='win'", [], |r| r.get::<_, String>(0))?, "W");
        let file = fs::read_dir(backups(home.path())?)?.next().unwrap()?.path();
        let backup = Connection::open(file)?;
        assert_eq!(version(&backup), 8);
        assert_eq!(rows(&backup)?, old);
        Ok(())
    }

    #[test]
    fn version_nine_keeps_existing_jobs_and_backs_up_the_queue_once() -> Result<()> {
        let home = tempfile::tempdir()?;
        let db = Connection::open(home.path().join("runner.db"))?;
        db.execute_batch(SCHEMA.split_once(FROM_NINE).unwrap().0)?;
        crate::shared::example::fill(&db);
        db.execute_batch(
            "INSERT INTO project_registry VALUES (1,'FN','fan-noise');
             INSERT INTO experiment VALUES (1,1,2,3,4,NULL,NULL,'test');
             UPDATE job SET experiment_id=1 WHERE id='J1';",
        )?;
        drop(db);
        for _ in 0..2 {
            let db = open(home.path())?;
            assert_eq!(version(&db), VERSION);
            assert_eq!(db.query_row("SELECT count(*) FROM job WHERE python IS NULL", [], |r| r.get::<_, u32>(0))?, 4);
            assert!(!db.prepare("SELECT 1 FROM attempt WHERE cpu_seconds IS NOT NULL")?.exists([])?);
            assert!(db.execute("UPDATE attempt SET cpu_seconds=-1", []).is_err());
            assert_eq!(db.query_row("SELECT experiment_id FROM job WHERE id='J1'", [], |r| r.get::<_, i64>(0))?, 1);
            assert!(!db.prepare("SELECT 1 FROM submission_receipt")?.exists([])?);
            for invalid in ["bad", "null", "[]"] {
                assert!(db.execute("UPDATE job SET python=? WHERE id='J1'", [invalid]).is_err());
            }
        }
        let mut copies = fs::read_dir(backups(home.path())?)?;
        let old = Connection::open(copies.next().unwrap()?.path())?;
        assert!(copies.next().is_none());
        assert_eq!(version(&old), 9);
        assert_eq!(old.query_row("SELECT experiment_id FROM job WHERE id='J1'", [], |r| r.get::<_, i64>(0))?, 1);
        assert!(old.prepare("SELECT python FROM job").is_err());
        assert!(old.prepare("SELECT 1 FROM submission_receipt").is_err());
        Ok(())
    }

    #[test]
    fn daily_copies_see_committed_wal_data_once_and_keep_seven() {
        let home = tempfile::tempdir().unwrap();
        let mut db = open(home.path()).unwrap();
        let folder = backups(home.path()).unwrap();
        for name in ["version-1-1.db", "runner-local.db", "manual.db"] {
            fs::write(folder.join(name), "keep this").unwrap();
        }
        for day in 1..=9 {
            db.execute("INSERT OR REPLACE INTO setting VALUES ('queue_paused_by', ?)", [day.to_string()]).unwrap();
            let tx = db.transaction().unwrap();
            tx.execute("DELETE FROM setting", []).unwrap();
            daily(home.path(), &format!("2026-01-{day:02}")).unwrap();
            tx.commit().unwrap();
        }
        daily(home.path(), "2026-01-09").unwrap();
        assert_eq!(fs::read_dir(&folder).unwrap().count(), KEEP + 3);
        assert!(!folder.join("runner-2026-01-02.db").exists());
        for day in 3..=9 {
            let file = folder.join(format!("runner-2026-01-{day:02}.db"));
            let copy = Connection::open_with_flags(file, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
            assert_eq!(crate::queue::paused_by(&copy).unwrap(), Some(day.to_string()));
        }
    }

    #[test]
    fn failed_copy_does_not_publish_or_prune() {
        let home = tempfile::tempdir().unwrap();
        let folder = backups(home.path()).unwrap();
        for day in 1..=8 {
            fs::write(folder.join(format!("runner-2026-01-{day:02}.db")), "keep").unwrap();
        }
        fs::write(home.path().join("runner.db"), "not a database").unwrap();
        assert!(daily(home.path(), "2026-01-09").is_err());
        assert_eq!(fs::read_dir(folder).unwrap().count(), 8);
    }

    #[test]
    fn migration_rolls_back_every_table_on_failure() {
        let home = tempfile::tempdir().unwrap();
        let db = version_one(home.path());
        db.execute_batch("CREATE TABLE run_control (id INTEGER)").unwrap();
        drop(db);
        assert!(open(home.path()).is_err());
        let db = Connection::open(home.path().join("runner.db")).unwrap();
        assert_eq!(version(&db), 1);
        assert!(db.prepare("SELECT * FROM submission_source").is_err());
        assert!(db.prepare("SELECT * FROM job_input").is_err());
    }
}
