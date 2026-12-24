//! The page Files: what lies in the job folders.

mod clean;
mod fetch;
mod paths;
mod remote;
mod work;
#[cfg(test)]
mod work_tests;

pub use clean::{KIND, expire, undo};
pub use paths::Restored;
pub use remote::Receiving;
#[cfg(test)]
pub use work::resolve;
pub use work::{Prepared, Source, commit, prepare, resolve_from};

use crate::shared::{Result, seconds};
use comsolq_shared::Answer;
use comsolq_shared::files::{Folder, Inside, Kind, Request, Sizes};
use rusqlite::types::{FromSql, FromSqlError, FromSqlResult, ValueRef};
use rusqlite::{Connection, Row};
use std::collections::HashMap;

/// Sizes are MB on the pages.
const MB: f64 = 1024.0 * 1024.0;

pub fn act(db: &Connection, request: Request) -> Result<Answer> {
    match request {
        Request::Inside { folder } => Ok(Answer::Inside { files: inside(db, &folder)?, folder }),
    }
}

/// Every folder with the size of each kind of file.
pub fn read(db: &Connection) -> Result<Vec<Folder>> {
    let mut sizes: HashMap<i64, (Sizes, bool)> = HashMap::new();
    let mut query = db.prepare_cached(
        "SELECT submission_id, category, sum(bytes), min(fetched_at IS NOT NULL) FROM file
         WHERE state IN ('ready', 'bad') GROUP BY submission_id, category",
    )?;
    let mut rows = query.query([])?;
    while let Some(row) = rows.next()? {
        let AKind(kind) = row.get(1)?;
        let (sizes, unfetched) = sizes.entry(row.get(0)?).or_default();
        *sizes.of_mut(kind) = row.get::<_, f64>(2)? / MB;
        *unfetched |= kind == Kind::Results && !row.get::<_, bool>(3)?;
    }

    let mut query = db.prepare_cached(
        "SELECT s.id, s.name, s.project, s.agent, s.folder, count(j.id), min(j.ended_at IS NOT NULL), max(j.ended_at)
         FROM submission s JOIN job j ON j.submission_id = s.id GROUP BY s.id ORDER BY s.id DESC",
    )?;
    let folders = query.query_map([], |row: &Row| {
        let id: i64 = row.get(0)?;
        let (sizes, unfetched) = sizes.get(&id).copied().unwrap_or_default();
        Ok(Folder {
            id: format!("J{id}"),
            name: row.get(1)?,
            project: row.get(2)?,
            agent: row.get(3)?,
            path: row.get(4)?,
            runs: row.get(5)?,
            open: !row.get::<_, bool>(6)?,
            ended_at: row.get::<_, Option<i64>>(7)?.map_or(0.0, seconds),
            sizes,
            unfetched,
        })
    })?;
    Ok(folders.collect::<rusqlite::Result<_>>()?)
}

/// Files of the same name from several runs are one entry. In the table their path begins with the run.
fn inside(db: &Connection, folder: &str) -> Result<Vec<Inside>> {
    let mut query = db.prepare_cached(
        "SELECT category, CASE WHEN job_id IS NOT NULL AND substr(path, 1, length(job_id) + 1) = job_id || '/'
                               THEN substr(path, length(job_id) + 2) ELSE path END AS name, sum(bytes), count(*)
         FROM file WHERE submission_id = ? AND state IN ('ready', 'bad') GROUP BY category, name",
    )?;
    let number: i64 = folder.trim_start_matches('J').parse()?;
    let files = query.query_map([number], |row| {
        let AKind(category) = row.get(0)?;
        Ok(Inside { category, name: row.get(1)?, mb: row.get::<_, f64>(2)? / MB, times: row.get(3)? })
    })?;
    Ok(files.collect::<rusqlite::Result<_>>()?)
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
                Inside { category: Kind::Original, name: "Clip.java".into(), mb: 1.0, times: 1 },
                Inside { category: Kind::Results, name: "force.csv".into(), mb: 2.0, times: 2 },
            ]
        );
    }
}
