//! The commands of the page Files.

use crate::shared::{Args, Failure, Runner, absolute, fields, job, table};
use comsolq_pages::files::{FilesIntent, FilesView, FolderRow, Memory, Order};
use comsolq_pages::shared::Next;
use comsolq_shared::Answer;
use comsolq_shared::files::Kind;
use comsolq_shared::work::Action;
use std::collections::HashMap;

pub fn fetch(mut args: Args) -> Result<Action, Failure> {
    let to = absolute(args.required("--to")?)?;
    let replace = args.flag("--replace");
    let (jobs, mut kinds) = selection(args)?;
    if jobs.is_empty() {
        return Err(Failure::refused("Name the jobs to fetch."));
    }
    if kinds.is_empty() {
        kinds.push(Kind::Results);
    }
    Ok(Action::Fetch { jobs, kinds, to, replace })
}

pub fn clean(mut args: Args) -> Result<Action, Failure> {
    let older_seconds = args.seconds("--older")?;
    let unfetched = args.flag("--unfetched");
    let preview = args.value("--preview")?;
    let mut files = vec![];
    while let Some(file) = args.value("--file")? {
        comsolq_shared::files::file_folder(&file).map_err(Failure::refused)?;
        files.push(file);
    }
    let (jobs, kinds) = selection(args)?;
    if !files.is_empty() {
        if !jobs.is_empty() || !kinds.is_empty() || older_seconds.is_some() {
            return Err(Failure::refused("Use --file alone, without jobs, kinds or --older."));
        }
        return Ok(Action::Clean { jobs, kinds, files: Some(files), older_seconds, unfetched, preview });
    }
    if jobs.is_empty() != older_seconds.is_some() {
        return Err(Failure::refused("Name jobs or give their age with --older 30d."));
    }
    if kinds.is_empty() {
        return Err(Failure::refused("Name the kinds to clean, for example model or other."));
    }
    Ok(Action::Clean { files: None, jobs, kinds, older_seconds, unfetched, preview })
}

fn selection(mut args: Args) -> Result<(Vec<String>, Vec<Kind>), Failure> {
    let mut jobs = Vec::new();
    let mut kinds = Vec::new();
    while let Some(word) = args.word() {
        if word == "all" {
            kinds = Kind::ALL.to_vec();
        } else if let Some(kind) = Kind::ALL.into_iter().find(|k| k.id() == word) {
            if !kinds.contains(&kind) {
                kinds.push(kind);
            }
        } else {
            jobs.push(job(word)?);
        }
    }
    args.done()?;
    Ok((jobs, kinds))
}

pub fn files(runner: &Runner, mut args: Args) -> Result<String, Failure> {
    let mut filters = Vec::new();
    let older = args.seconds("--older")?;
    let (mine, project) = args.project()?;
    filters.extend(project.map(|name| FilesIntent::Project { name: Some(name) }));
    filters.extend(args.value("--search")?.map(|text| FilesIntent::Find { text }));
    if let Some(name) = args.value("--sort")? {
        filters.push(FilesIntent::Sort { order: order(&name)? });
    }
    let folder = args.word();
    args.done()?;
    if let Some(folder) = folder {
        if mine || !filters.is_empty() || older.is_some() {
            return Err(Failure::refused("Use filters on the list of folders, or name one folder."));
        }
        return inside(runner, folder);
    }
    let mut state = runner.list_state(mine)?;
    if let Some(seconds) = older {
        state.folders.retain(|folder| !folder.open && folder.ended_at < state.now - seconds as f64);
    }
    if runner.json && filters.is_empty() {
        return Ok(fields(&state, &["now", "folders"]));
    }
    let mut memory = Memory::default();
    for filter in filters {
        let mut next = memory.act(filter, &state).map_err(Failure::refused)?;
        while let Next::Ask(request) = next {
            let answer = runner.ask(request.clone())?;
            memory.answered(&request, &answer);
            next = memory.next_page();
        }
    }
    let view = memory.view(&state);
    if runner.json {
        let mut by_id: HashMap<_, _> = state.folders.into_iter().map(|f| (f.id.clone(), f)).collect();
        let folders: Vec<_> =
            view.unfinished.iter().chain(&view.rows).filter_map(|row| by_id.remove(&row.id)).collect();
        return Ok(serde_json::json!({"now": state.now, "folders": folders}).to_string());
    }
    Ok(text(&view))
}

fn order(name: &str) -> Result<Order, Failure> {
    let all = [
        ("newest", Order::Newest),
        ("name", Order::Name),
        ("original", Order::Original),
        ("results", Order::Results),
        ("model", Order::Model),
        ("logs", Order::Logs),
        ("other", Order::Other),
        ("all", Order::All),
    ];
    let found = all.iter().find(|(word, _)| *word == name).map(|(_, order)| *order);
    found.ok_or_else(|| Failure::refused(format!("--sort is one of {}.", all.map(|(word, _)| word).join(", "))))
}

fn text(view: &FilesView) -> String {
    if !view.nothing.is_empty() {
        return view.nothing.clone();
    }
    let size = |text: &str| if text.is_empty() { "-".to_owned() } else { text.to_owned() };
    let line = |row: &FolderRow| {
        let name = [row.id.clone(), row.name.clone()].join("  ");
        [name].into_iter().chain(row.sizes.iter().map(|s| size(&s.text))).chain([size(&row.all)]).collect::<Vec<_>>()
    };
    let head = ["folder"].into_iter().chain(Kind::ALL.map(Kind::id)).chain(["all"]).map(Into::into).collect();
    let sum = ["together".to_owned()].into_iter().chain(view.columns.iter().map(|c| c.size.clone())).collect();
    let rows: Vec<Vec<String>> =
        [head].into_iter().chain(view.unfinished.iter().chain(&view.rows).map(line)).chain([sum]).collect();
    let right: Vec<usize> = (1..rows[0].len()).collect();
    format!("{}\n{}", table(&rows, &right), view.free)
}

fn inside(runner: &Runner, folder: String) -> Result<String, Failure> {
    let answer = runner.ask(comsolq_shared::files::Request::Details { folder: folder.clone() })?;
    let Answer::Folder { files, path } = &answer else {
        return Err(Failure::refused("The engine did not name the files."));
    };
    if runner.json {
        return Ok(serde_json::json!({ "folder": folder, "path": path, "files": files }).to_string());
    }
    let stamp = |at: Option<f64>| at.map_or_else(|| "—".to_string(), comsolq_shared::words::stamp);
    let rows = files
        .iter()
        .map(|file| {
            vec![
                file.category.id().into(),
                file.name.clone(),
                comsolq_shared::words::size(file.mb),
                stamp(file.created_at),
                stamp(file.modified_at),
            ]
        })
        .collect::<Vec<_>>();
    Ok(format!("{}\n{}", path, table(&rows, &[2])).trim_end().into())
}
