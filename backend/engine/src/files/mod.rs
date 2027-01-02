mod clean;
mod fetch;
mod paths;
mod remote;
mod work;
#[cfg(test)]
mod work_tests;

pub use clean::{KIND, expire, recover, undo};
pub use paths::Restored;
pub use remote::Receiving;
#[cfg(test)]
pub use work::resolve;
pub use work::{Prepared, Source, commit, prepare, resolve_from};

use crate::shared::{Result, seconds};
use comsolq_shared::Answer;
use comsolq_shared::experiment::Experiment;
use comsolq_shared::files::{Folder, Inside, Kind, Request, Sizes};
use rusqlite::types::{FromSql, FromSqlError, FromSqlResult, ValueRef};
use rusqlite::{Connection, Row};
use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::time::UNIX_EPOCH;

/// Sizes are MB on the pages.
const MB: f64 = 1024.0 * 1024.0;

pub fn act(db: &Connection, request: Request) -> Result<Answer> {
    match request {
        Request::Inside { folder } => Ok(Answer::Inside { files: inside(db, &folder)?, folder }),
        Request::Details { folder } => {
            let number = folder.strip_prefix('J').and_then(|id| id.parse::<i64>().ok());
            let missing = || Answer::refused(format!("There is no folder \"{folder}\". `comsolq files` names them."));
            let Some(id) = number.filter(|id| format!("J{id}") == folder) else { return Ok(missing()) };
            let mut query = db.prepare_cached(
                "SELECT folder FROM submission WHERE id=?1 AND EXISTS (SELECT 1 FROM job WHERE submission_id=?1)",
            )?;
            let mut rows = query.query([id])?;
            let Some(row) = rows.next()? else { return Ok(missing()) };
            let path: String = row.get(0)?;
            let mut files = inside(db, &folder)?;
            file_times(Path::new(&path), &mut files);
            Ok(Answer::Folder { path, files })
        }
        Request::Index { folders } => {
            let mut index = HashMap::new();
            let mut roots = db.prepare_cached("SELECT folder FROM submission WHERE id=?")?;
            for search in folders {
                let mut files = inside(db, &search.id)?;
                files.retain(|file| search.accepts(file));
                if !files.is_empty() {
                    let id: i64 = search.id.trim_start_matches('J').parse()?;
                    let root: String = roots.query_row([id], |r| r.get(0))?;
                    file_times(Path::new(&root), &mut files);
                }
                index.insert(search.id, files);
            }
            Ok(Answer::Index(index))
        }
    }
}

/// Temporary triggers share the writer transaction. Rollback also discards its invalidations.
pub fn track(db: &Connection) -> Result<()> {
    db.execute_batch("CREATE TEMP TABLE dirty_folder (id INTEGER PRIMARY KEY)")?;
    for (table, column, fields) in [
        ("submission", "id", "name, project, agent, folder"),
        ("job", "submission_id", "submission_id, ended_at, state, experiment_id"),
        ("file", "submission_id", "submission_id, category, path, bytes, state, fetched_at"),
    ] {
        for (action, event, refs) in [
            ("add", "INSERT".to_owned(), &["NEW"][..]),
            ("drop", "DELETE".to_owned(), &["OLD"][..]),
            ("change", format!("UPDATE OF {fields}"), &["OLD", "NEW"][..]),
        ] {
            let mark = refs
                .iter()
                .map(|row| format!("INSERT INTO dirty_folder VALUES ({row}.{column}) ON CONFLICT DO NOTHING;"))
                .collect::<String>();
            db.execute_batch(&format!(
                "CREATE TEMP TRIGGER folder_{table}_{action} AFTER {event} ON {table}
                BEGIN {mark} END;"
            ))?;
        }
    }
    Ok(())
}

pub fn refresh(db: &Connection, folders: &mut Vec<Folder>) -> Result<()> {
    let mut dirty = db.prepare_cached("SELECT id FROM dirty_folder")?;
    let ids = dirty
        .query_map([], |row| Ok(format!("J{}", row.get::<_, i64>(0)?)))?
        .collect::<rusqlite::Result<std::collections::HashSet<_>>>()?;
    if ids.is_empty() {
        return Ok(());
    }
    let changed = collect(db, true)?;
    db.execute("DELETE FROM dirty_folder", [])?;
    folders.retain(|f| !ids.contains(&f.id));
    folders.extend(changed);
    folders.sort_by(|a, b| b.id.len().cmp(&a.id.len()).then_with(|| b.id.cmp(&a.id)));
    Ok(())
}

pub fn read(db: &Connection) -> Result<Vec<Folder>> {
    collect(db, false)
}

fn collect(db: &Connection, partial: bool) -> Result<Vec<Folder>> {
    let only = if partial { "AND submission_id IN (SELECT id FROM dirty_folder)" } else { "" };
    let mut experiments = HashMap::<i64, BTreeMap<String, Experiment>>::new();
    let mut numbered = db.prepare_cached(&format!("SELECT * FROM current_experiment WHERE 1 {only}"))?;
    let mut rows = numbered.query([])?;
    while let Some(row) = rows.next()? {
        if let Some(experiment) = crate::experiments::from_row(row)? {
            experiments.entry(row.get("submission_id")?).or_default().insert(row.get("job_id")?, experiment);
        }
    }
    let mut sizes: HashMap<i64, (Sizes, u32, u32)> = HashMap::new();
    let mut query = db.prepare_cached(&format!(
        "SELECT submission_id, category, sum(bytes), sum(fetched_at IS NULL), count(*) FROM file
         WHERE state IN ('ready', 'bad') {only} GROUP BY submission_id, category"
    ))?;
    let mut rows = query.query([])?;
    while let Some(row) = rows.next()? {
        let AKind(kind) = row.get(1)?;
        let (sizes, unfetched, files) = sizes.entry(row.get(0)?).or_default();
        *sizes.of_mut(kind) = row.get::<_, f64>(2)? / MB;
        *files += row.get::<_, u32>(4)?;
        if kind == Kind::Results {
            *unfetched = row.get(3)?;
        }
    }

    let mut query = db.prepare_cached(&format!(
        "SELECT s.id, s.name, s.project, s.agent, s.folder, count(j.id), min(j.ended_at IS NOT NULL), max(j.ended_at)
         FROM submission s JOIN job j ON j.submission_id = s.id {only} GROUP BY s.id ORDER BY s.id DESC"
    ))?;
    let folders = query.query_map([], |row: &Row| {
        let id: i64 = row.get(0)?;
        let (sizes, unfetched_count, files) = sizes.get(&id).copied().unwrap_or_default();
        Ok(Folder {
            id: format!("J{id}"),
            experiments: experiments.remove(&id).unwrap_or_default(),
            name: row.get(1)?,
            project: row.get(2)?,
            agent: row.get(3)?,
            path: row.get(4)?,
            runs: row.get(5)?,
            files,
            open: !row.get::<_, bool>(6)?,
            ended_at: row.get::<_, Option<i64>>(7)?.map_or(0.0, seconds),
            sizes,
            unfetched: unfetched_count > 0,
            unfetched_count,
        })
    })?;
    Ok(folders.collect::<rusqlite::Result<_>>()?)
}

/// Preserve the run prefix. It is part of both the file identity and its path on disk.
fn inside(db: &Connection, folder: &str) -> Result<Vec<Inside>> {
    let mut query = db.prepare_cached(
        "SELECT category, path, bytes, category='results' AND fetched_at IS NULL
         FROM file WHERE submission_id = ? AND state IN ('ready', 'bad') ORDER BY category, path",
    )?;
    let number: i64 = folder.trim_start_matches('J').parse()?;
    let files = query.query_map([number], |row| {
        let AKind(category) = row.get(0)?;
        let name: String = row.get(1)?;
        Ok(Inside {
            category,
            name,
            created_at: None,
            modified_at: None,
            mb: row.get::<_, f64>(2)? / MB,
            unfetched: row.get(3)?,
        })
    })?;
    Ok(files.collect::<rusqlite::Result<_>>()?)
}

fn file_times(root: &Path, files: &mut [Inside]) {
    let mut parents = HashMap::new();
    for file in files {
        // Check each parent once per listing, never follow a junction or a symbolic link.
        if paths::relative(&file.name).is_ok() {
            let path = root.join(file.category.id()).join(&file.name);
            if let Some(dir) = path.parent()
                && *parents
                    .entry(dir.to_owned())
                    .or_insert_with(|| paths::directory(dir).is_ok_and(|existing| existing == dir))
                && let Ok(Some(info)) = paths::metadata(&path)
                && info.is_file()
            {
                let seconds_since =
                    |time: std::time::SystemTime| time.duration_since(UNIX_EPOCH).ok().map(|d| d.as_secs_f64());
                file.created_at = info.created().ok().and_then(seconds_since);
                file.modified_at = info.modified().ok().and_then(seconds_since);
            }
        }
    }
}

struct AKind(Kind);

impl FromSql for AKind {
    fn column_result(value: ValueRef) -> FromSqlResult<Self> {
        let name = value.as_str()?;
        Kind::ALL.into_iter().find(|kind| kind.id() == name).map(Self).ok_or(FromSqlError::InvalidType)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shared::example;

    #[test]
    fn only_committed_folder_changes_replace_cached_rows() -> Result<()> {
        let db = example::database();
        track(&db)?;
        let mut cached = read(&db)?;
        for command in [
            "BEGIN; DELETE FROM file; ROLLBACK;",
            "UPDATE file SET bytes=bytes+1024 WHERE submission_id=1",
            "UPDATE submission SET name='layer-stack' WHERE id=2",
            "DELETE FROM file WHERE submission_id=2",
        ] {
            db.execute_batch(command)?;
            refresh(&db, &mut cached)?;
            assert_eq!(cached, read(&db)?);
        }
        Ok(())
    }

    #[test]
    fn a_folder_has_the_size_of_each_kind_and_its_files() {
        let db = example::database();
        // A folder remains visible even after every run in it was superseded.
        db.execute("UPDATE job SET latest=0 WHERE id='J1'", []).unwrap();
        let folders = read(&db).unwrap();
        assert_eq!(
            folders.iter().map(|f| (&*f.id, f.runs, f.open)).collect::<Vec<_>>(),
            [("J2", 3, true), ("J1", 1, false)]
        );
        let done = &folders[1];
        assert_eq!((done.sizes.original, done.sizes.results, done.sizes.model), (1.0, 3.0, 0.0));
        assert!(done.unfetched);

        let files = inside(&db, "J2").unwrap();
        assert_eq!(
            files,
            [
                Inside {
                    created_at: None,
                    modified_at: None,
                    category: Kind::Original,
                    name: "Clip.java".into(),
                    mb: 1.0,
                    unfetched: false
                },
                Inside {
                    created_at: None,
                    modified_at: None,
                    category: Kind::Results,
                    name: "J2.1/force.csv".into(),
                    mb: 1.0,
                    unfetched: true
                },
                Inside {
                    created_at: None,
                    modified_at: None,
                    category: Kind::Results,
                    name: "J2.2/force.csv".into(),
                    mb: 1.0,
                    unfetched: true
                },
            ]
        );
    }
}
