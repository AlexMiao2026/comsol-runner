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
        Request::Index { folders } => {
            let mut index = HashMap::new();
            for id in folders {
                index.insert(id.clone(), inside(db, &id)?);
            }
            Ok(Answer::Report(Box::new(comsolq_shared::work::Report {
                code: 0,
                undo: None,
                message: String::new(),
                data: serde_json::to_value(index)?,
            })))
        }
    }
}

/// Every folder with the size of each kind of file.
pub fn read(db: &Connection) -> Result<Vec<Folder>> {
    let mut sizes: HashMap<i64, (Sizes, u32, u32)> = HashMap::new();
    let mut query = db.prepare_cached(
        "SELECT submission_id, category, sum(bytes), sum(fetched_at IS NULL), count(*) FROM file
         WHERE state IN ('ready', 'bad') GROUP BY submission_id, category",
    )?;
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

    let mut query = db.prepare_cached(
        "SELECT s.id, s.name, s.project, s.agent, s.folder, count(j.id), min(j.ended_at IS NOT NULL), max(j.ended_at)
         FROM submission s JOIN job j ON j.submission_id = s.id GROUP BY s.id ORDER BY s.id DESC",
    )?;
    let folders = query.query_map([], |row: &Row| {
        let id: i64 = row.get(0)?;
        let (sizes, unfetched_count, files) = sizes.get(&id).copied().unwrap_or_default();
        Ok(Folder {
            id: format!("J{id}"),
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
        Ok(Inside { category, name: row.get(1)?, mb: row.get::<_, f64>(2)? / MB, unfetched: row.get(3)? })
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
                Inside { category: Kind::Original, name: "Clip.java".into(), mb: 1.0, unfetched: false },
                Inside { category: Kind::Results, name: "J2.1/force.csv".into(), mb: 1.0, unfetched: true },
                Inside { category: Kind::Results, name: "J2.2/force.csv".into(), mb: 1.0, unfetched: true },
            ]
        );
    }
}
