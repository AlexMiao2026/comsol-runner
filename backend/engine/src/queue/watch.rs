//! The queue owns the ordered watch log, including while it has no readers.
use crate::shared::Result;
use comsolq_shared::queue::progress::{Progress, Totals, has_project, saved, summary};
use comsolq_shared::queue::watch::{Delta, Frame, Status, changes};
use comsolq_shared::work::Report;
use comsolq_shared::{Answer, State};
use rusqlite::{Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::BTreeMap;

const KEEP: i64 = 4096;
const PAGE: i64 = 64;
const PAGE_BYTES: usize = 1024 * 1024;

#[cfg(test)]
mod tests;

#[derive(Default)]
pub struct Journal {
    previous: Option<State>,
    head: String,
}

// Keep the totals as of each change. Looking them up at delivery would give
// an old pause, failure or completion the numbers of a later event.
#[derive(Serialize, Deserialize)]
struct Entry<'a> {
    frame: Frame<'a>,
    projects: BTreeMap<String, Progress<'a>>,
    removed_from: Vec<String>,
}

impl Journal {
    pub fn record(&mut self, db: &mut Connection, state: &State) -> Result<()> {
        let before = self.previous.as_ref();
        let Delta { same_order, changed, removed } = changes(before, state, None);
        let all = before.is_none_or(|old| old.paused != state.paused);
        let history =
            before.is_none_or(|old| old.run_counts != state.run_counts || old.project_counts != state.project_counts);
        if !all && !history && changed.is_empty() && removed.is_empty() {
            return Ok(());
        }

        let mut groups = BTreeMap::new();
        let mut include = |name| {
            groups.entry(name).or_insert_with(|| Totals::new(saved(state, Some(name))));
        };
        if all {
            for name in state.projects.iter().chain(state.folders.iter().map(|f| &f.project)) {
                include(name.as_str());
            }
        }
        if history || all {
            for name in state.project_counts.keys().chain(before.into_iter().flat_map(|s| s.project_counts.keys())) {
                if all || before.and_then(|s| s.project_counts.get(name)) != state.project_counts.get(name) {
                    include(name.as_str());
                }
            }
        }
        for &i in &changed {
            include(&state.jobs[i].project);
        }
        for (_, project) in &removed {
            include(project);
        }
        for job in &state.jobs {
            if let Some(group) = groups.get_mut(job.project.as_str()) {
                group.add(state, job, None);
            }
        }
        let entry = Entry {
            frame: Frame {
                kind: if before.is_some() { "update" } else { "snapshot" }.into(),
                progress: summary(state, None, None),
                jobs: changed.iter().map(|&i| Status::of(state, &state.jobs[i])).collect(),
                removed: removed.iter().map(|(id, _)| id.clone()).collect(),
                cursor: None,
                reset: before.is_none().then(|| "engineRestart".into()),
                replayed: false,
            },
            projects: groups
                .into_iter()
                .map(|(name, totals)| (name.to_owned(), totals.finish(state, Some(name), None, false)))
                .collect(),
            removed_from: removed.iter().map(|(_, name)| name.clone()).collect(),
        };
        let payload = serde_json::to_string(&entry)?;
        let tx = db.transaction()?;
        let (sequence, head): (i64, String) =
            tx.query_row("INSERT INTO watch_event(payload) VALUES (?) RETURNING sequence, cursor", [payload], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })?;
        tx.execute("DELETE FROM watch_event WHERE sequence <= ?", [sequence - KEEP])?;
        tx.commit()?;
        self.head = head;
        // No folders, timeline, file metadata or machine sample history in this baseline.
        let old = self.previous.get_or_insert_with(State::default);
        if same_order {
            for i in changed {
                old.jobs[i].clone_from(&state.jobs[i]);
            }
        } else {
            old.jobs.clone_from(&state.jobs);
        }
        old.machines.clone_from(&state.machines);
        old.paused = state.paused;
        old.run_counts = state.run_counts;
        if history {
            old.project_counts.clone_from(&state.project_counts);
        }
        Ok(())
    }

    pub fn read(&self, db: &Connection, state: &State, project: Option<&str>, after: Option<&str>) -> Result<Answer> {
        if after.is_none()
            && let Some(name) = project
            && !has_project(state, name)
        {
            return Ok(Answer::refused(format!("No project named {name}.")));
        }
        if after == Some(&self.head) {
            return Ok(page(&[], &self.head, false));
        }
        let start = match after {
            None => None,
            Some(cursor) => db
                .query_row("SELECT sequence FROM watch_event WHERE cursor=?", [cursor], |r| r.get::<_, i64>(0))
                .optional()?,
        };
        let Some(start) = start else {
            let snapshot = Frame {
                kind: "snapshot".into(),
                progress: summary(state, project, None),
                jobs: state
                    .jobs
                    .iter()
                    .filter(|job| project.is_none_or(|p| job.project == p))
                    .map(|job| Status::of(state, job))
                    .collect(),
                removed: vec![],
                cursor: Some(self.head.clone()),
                reset: after.map(|_| "cursorUnavailable".into()),
                replayed: false,
            };
            return Ok(page(&[snapshot], &self.head, false));
        };

        let mut query =
            db.prepare_cached("SELECT cursor,payload FROM watch_event WHERE sequence > ? ORDER BY sequence LIMIT ?")?;
        let mut rows = query.query([start, PAGE])?;
        let mut cursor = String::new();
        let mut events = Vec::new();
        let mut bytes = 0;
        while let Some(row) = rows.next()? {
            let payload: String = row.get(1)?;
            if bytes > 0 && bytes + payload.len() > PAGE_BYTES {
                break;
            }
            bytes += payload.len();
            cursor = row.get(0)?;
            let Entry { mut frame, mut projects, removed_from } = serde_json::from_str(&payload)?;
            if let Some(name) = project {
                let Some(progress) = projects.remove(name) else { continue };
                frame.progress = progress;
                frame.jobs.retain(|job| job.project == name);
                frame.removed = frame
                    .removed
                    .into_iter()
                    .zip(removed_from)
                    .filter_map(|(id, p)| (p == name).then_some(id))
                    .collect();
            }
            frame.cursor = Some(cursor.clone());
            events.push(frame);
        }
        // Even a page entirely about other projects advances this reader.
        Ok(page(&events, &cursor, cursor != self.head))
    }
}

fn page(events: &[Frame], cursor: &str, more: bool) -> Answer {
    Answer::Report(Box::new(Report {
        message: String::new(),
        data: json!({ "events": events, "cursor": cursor, "more": more }),
        code: 0,
        undo: None,
    }))
}
