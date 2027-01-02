//! One engine subscription per client. The first line establishes the client's job map.
use super::progress::Scope;
use crate::shared::{Args, Failure, Runner};
use comsolq_shared::connection::{Connection, SILENCE, Unreachable};
use comsolq_shared::queue::watch::{Frame, Status, changes};
use comsolq_shared::{Answer, Request, State};
use std::io::{self, Write};

mod reconnect;

#[cfg(test)]
mod tests;

pub fn watch(runner: &Runner, mut args: Args) -> Result<u8, Failure> {
    let reconnect = args.flag("--reconnect");
    let after = args.value("--after")?;
    let scope = Scope::parse(args)?;
    if reconnect || after.is_some() {
        return reconnect::run(runner, scope, after);
    }
    let mut connection = Connection::open(&runner.home)?;
    connection.wait_at_most(Some(SILENCE)).map_err(Unreachable::from)?;
    connection.send(&runner.call(Request::Watch)).map_err(Unreachable::from)?;
    let mut out = io::stdout().lock();
    let mut state = None;
    loop {
        let answer = connection.receive().map_err(Unreachable::from)?.ok_or(Unreachable::NotRunning)?;
        if let Some(frame) = update(&scope, &mut state, answer)?
            && let Err(error) = write(&frame, &mut out, runner.json)
        {
            return output_error(error);
        }
    }
}

fn output_error(error: io::Error) -> Result<u8, Failure> {
    if error.kind() == io::ErrorKind::BrokenPipe {
        return Ok(0);
    }
    Err(Failure::refused(format!("Cannot write job changes. {error}")))
}

fn write(frame: &Frame, out: &mut impl Write, json: bool) -> io::Result<()> {
    if json {
        let mut line = serde_json::to_vec(frame)?;
        line.push(b'\n');
        out.write_all(&line)?;
    } else {
        if let Some(reason) = &frame.reset {
            writeln!(out, "Replacing the job list ({reason}).")?;
        }
        writeln!(out, "{}  {}", frame.kind, frame.progress.text())?;
        if let Some(cursor) = &frame.cursor {
            let label = if frame.replayed { "Replayed change" } else { "Cursor" };
            writeln!(out, "{label}  {cursor}")?;
        }
        for job in &frame.jobs {
            let status = if job.offline {
                "offline".into()
            } else if job.paused {
                "paused".into()
            } else {
                format!("{:?}", job.state).to_lowercase()
            };
            let display = job.experiment.as_ref().map_or(job.id.as_ref(), |e| e.display_id.as_str());
            let id = crate::experiments::label(display, &job.id);
            if job.percent == 0 && !job.stage.is_empty() {
                writeln!(out, "{id}  {}  {}  {status}  {}", job.project, job.name, job.stage)?;
            } else {
                writeln!(out, "{id}  {}  {}  {status}  {}%  {}", job.project, job.name, job.percent, job.stage)?;
            }
        }
        for id in &frame.removed {
            writeln!(out, "{id} left the live list.")?;
        }
    }
    out.flush()
}

fn update<'a>(
    scope: &'a Scope,
    current: &'a mut Option<Box<State>>,
    answer: Answer,
) -> Result<Option<Frame<'a>>, Failure> {
    let mut changed = Vec::new();
    let mut removed = Vec::new();
    let mut summary_changed = false;
    let first = current.is_none();
    match (answer, current.as_deref_mut()) {
        (Answer::State(next), before) => {
            if first {
                scope.check(&next)?;
            }
            if let Some(old) = before.as_deref() {
                summary_changed = old.paused != next.paused || scope.saved(old) != scope.saved(&next);
            }
            let delta = changes(before.as_deref(), &next, scope.0.as_deref());
            changed = delta.changed;
            removed = delta.removed.into_iter().map(|(id, _)| id).collect();
            *current = Some(next);
        }
        (Answer::Pulse(pulse), Some(state)) => {
            // A position can be reused after a retry. A helper can go offline without a job update.
            let connections_changed = state.machines.len() != pulse.machines.len()
                || state.machines.iter().zip(&pulse.machines).any(|(a, b)| a.id != b.id || a.online != b.online);
            if connections_changed
                || pulse.jobs.iter().any(|(i, job)| {
                    let old = &state.jobs[*i];
                    old.id != job.id || old.project != job.project
                })
            {
                let mut next = Box::new(state.clone());
                pulse.apply(&mut next);
                return update(scope, current, Answer::State(next));
            }
            for (i, job) in &pulse.jobs {
                if scope.includes(job) && Status::of(state, &state.jobs[*i]) != Status::of(state, job) {
                    changed.push(*i);
                }
            }
            pulse.apply(state);
        }
        (Answer::Refused { message }, _) => return Err(Failure::refused(message)),
        _ => return Err(Failure::refused("Expected the queue snapshot before its updates.")),
    }
    if !first && !summary_changed && changed.is_empty() && removed.is_empty() {
        return Ok(None);
    }
    let state = current.as_deref().unwrap();
    Ok(Some(Frame {
        kind: if first { "snapshot" } else { "update" }.into(),
        cursor: None,
        reset: None,
        replayed: false,
        progress: scope.progress(state),
        jobs: changed.into_iter().map(|i| Status::of(state, &state.jobs[i])).collect(),
        removed,
    }))
}
