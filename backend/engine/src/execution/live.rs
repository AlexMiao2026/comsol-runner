//! Workers publish only display fields here. Bookings, warnings and completion stay with the queue.
use super::{Event, Update};
use crate::queue::{BUILDING, COLLECTING};
use crate::shared::{now, seconds};
use comsolq_engine::runs::worker::remote::Activity;
use comsolq_shared::queue::{InUse, Job, JobState};
use comsolq_shared::{Answer, State, updates::Pulse};
use std::collections::HashMap;
use std::io;
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, sync_channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Default, Clone)]
pub(crate) struct Readings(Arc<Mutex<HashMap<String, Reading>>>);

#[derive(Clone, Default)]
pub(super) struct Reading(Arc<Mutex<Snapshot>>);

#[derive(Default)]
struct Snapshot {
    activity: Activity,
    launched: bool,
    modeling: Option<String>,
    start: i64,
    done: u32,
    total: Option<u32>,
    percent: u8,
    solving: bool,
    collecting: bool,
    usage: Option<(i64, InUse)>,
}

pub(crate) fn merge_progress(job: &mut Job, done: u32, total: Option<u32>, percent: u8) -> bool {
    let next = (job.step.done.max(done), total.or(job.step.total), job.percent.max(percent.min(99)));
    if next == (job.step.done, job.step.total, job.percent) {
        return false;
    }
    (job.step.done, job.step.total, job.percent) = next;
    job.end = None;
    true
}

impl Snapshot {
    fn stage(&self, job: &Job) -> Option<String> {
        if job.state != JobState::Running
            || job.paused
            || job.stage == "Checking the files"
            || job.stage == COLLECTING
            || job.start != Some(seconds(self.start))
        {
            return None;
        }
        let stage = if self.collecting {
            COLLECTING.into()
        } else if self.solving {
            String::new()
        } else if let Some(label) = self.activity.label(job.is_python()) {
            label
        } else if self.launched && !job.is_python() {
            self.modeling.clone().unwrap_or_else(|| BUILDING.into())
        } else if self.launched {
            String::new()
        } else {
            return None;
        };
        Some(stage)
    }

    fn apply_stage(&self, job: &mut Job) -> bool {
        let Some(stage) = self.stage(job) else {
            return false;
        };
        if stage == job.stage {
            return false;
        }
        job.stage = stage;
        true
    }
}

impl Reading {
    pub(super) fn activity(&self) -> Activity {
        self.0.lock().unwrap().activity.clone()
    }

    pub(super) fn observe(&self, update: &Update, at: i64) {
        let mut s = self.0.lock().unwrap();
        match update {
            Update::Event(Event::Progress { progress, percent }) => {
                s.modeling.clone_from(&progress.modeling);
                s.solving |= progress.started || progress.all_done;
                s.done = s.done.max(progress.done);
                s.total = progress.total.or(s.total);
                s.percent = s.percent.max(percent.unwrap_or(0));
            }
            Update::Event(Event::Usage(sample)) => {
                s.usage = (!sample.unavailable).then(|| (at, sample.in_use()));
            }
            Update::Event(Event::Started { .. }) => {
                s.activity.started();
                s.launched = true;
            }
            Update::Event(Event::Collecting) => s.collecting = true,
            Update::Unconfirmed { .. } => s.usage = None,
            _ => {}
        }
    }

    fn apply(&self, job: &mut Job, at: i64) -> bool {
        let s = self.0.lock().unwrap();
        if !job.is_active() || job.start != Some(seconds(s.start)) {
            return false;
        }
        let mut changed = merge_progress(job, s.done, s.total, s.percent);
        let offsets = s.activity.logs.offsets();
        if offsets != job.log_offsets {
            job.log_offsets = offsets;
            changed = true;
        }
        changed |= s.apply_stage(job);
        if let Some((time, usage)) = &s.usage
            && at.abs_diff(*time) < 10_000
            && job.in_use.as_ref() != Some(usage)
        {
            job.in_use = Some(usage.clone());
            changed = true;
        }
        changed
    }
}

impl Readings {
    pub(super) fn startup(&self, id: &str, start: i64) -> Option<String> {
        let reading = self.0.lock().unwrap().get(id).cloned()?;
        let s = reading.0.lock().unwrap();
        if s.start != start {
            return None;
        }
        s.activity.summary()
    }

    pub(crate) fn stages(&self, state: &mut State) {
        for job in state.jobs.iter_mut().filter(|j| j.is_active()) {
            if let Some(label) = self.stage(job) {
                job.stage = label;
            }
        }
    }

    pub(crate) fn stage(&self, job: &Job) -> Option<String> {
        let reading = self.0.lock().unwrap().get(&job.id).cloned()?;
        reading.0.lock().unwrap().stage(job)
    }

    pub(crate) fn log(&self, id: &str, start: i64, count: u32) -> Option<Vec<String>> {
        let reading = self.0.lock().unwrap().get(id).cloned()?;
        let snapshot = reading.0.lock().unwrap();
        if snapshot.start != start {
            return None;
        }
        let logs = snapshot.activity.logs.clone();
        drop(snapshot);
        (logs.offsets() != [0; 2]).then(|| logs.lines(count))
    }

    pub(super) fn register(&self, id: &str, start: i64) -> Reading {
        let reading = Reading(Arc::new(Mutex::new(Snapshot { start, ..Snapshot::default() })));
        self.0.lock().unwrap().insert(id.into(), reading.clone());
        reading
    }

    pub(super) fn remove(&self, id: &str) {
        self.0.lock().unwrap().remove(id);
    }

    fn update(&self, job: &mut Job, at: i64) -> bool {
        let reading = self.0.lock().unwrap().get(&job.id).cloned();
        reading.is_some_and(|r| r.apply(job, at))
    }

    pub(crate) fn apply(&self, state: &mut State) {
        let at = now();
        for job in state.jobs.iter_mut().filter(|job| job.is_active()) {
            self.update(job, at);
        }
    }

    // Local windows and windows connected through a helper share this subscription path.
    pub(crate) fn subscribe(&self, output: SyncSender<Answer>) -> io::Result<SyncSender<Answer>> {
        let (input, news) = sync_channel(1);
        let live = self.clone();
        std::thread::Builder::new().name("live readings".into()).spawn(move || {
            let _ = live.stream(news, |answer| output.send(answer).map_err(io::Error::other));
        })?;
        Ok(input)
    }

    // Only the subscription thread touches its copy. Keep active rows, not the full timeline.
    // Bound redraws during a burst without making a worker wait for a socket or SQLite.
    fn stream(&self, news: Receiver<Answer>, mut send: impl FnMut(Answer) -> io::Result<()>) -> io::Result<()> {
        let mut rows = HashMap::<usize, Job>::new();
        let mut machines = Vec::new();
        let mut clock = 0.0_f64;
        loop {
            let message = if rows.is_empty() {
                news.recv().map_err(|_| RecvTimeoutError::Disconnected)
            } else {
                news.recv_timeout(Duration::from_millis(100))
            };
            let at = now();
            match message {
                Ok(Answer::State(mut state)) => {
                    self.apply(&mut state);
                    rows.clear();
                    rows.extend(
                        state.jobs.iter().enumerate().filter(|(_, j)| j.is_active()).map(|(i, j)| (i, j.clone())),
                    );
                    machines.clone_from(&state.machines);
                    clock = clock.max(state.now);
                    state.now = clock;
                    send(Answer::State(state))?;
                }
                Ok(Answer::Pulse(mut pulse)) => {
                    machines.clone_from(&pulse.machines);
                    clock = clock.max(pulse.now);
                    pulse.now = clock;
                    for (index, job) in &pulse.jobs {
                        if job.is_active() {
                            rows.insert(*index, job.clone());
                        } else {
                            rows.remove(index);
                        }
                    }
                    // A busy peer may keep the socket readable continuously.
                    for (&index, job) in &mut rows {
                        if self.update(job, at) {
                            if let Some((_, row)) = pulse.jobs.iter_mut().find(|(i, _)| *i == index) {
                                row.clone_from(job);
                            } else {
                                pulse.jobs.push((index, job.clone()));
                            }
                        }
                    }
                    send(Answer::Pulse(pulse))?;
                }
                Ok(other) => send(other)?,
                Err(RecvTimeoutError::Disconnected) => return Ok(()),
                Err(RecvTimeoutError::Timeout) => {
                    let changed: Vec<_> = rows
                        .iter_mut()
                        .filter_map(|(&index, job)| self.update(job, at).then(|| (index, job.clone())))
                        .collect();
                    if !changed.is_empty() {
                        clock = clock.max(seconds(at));
                        send(Answer::Pulse(Box::new(Pulse::readings(clock, machines.clone(), changed))))?;
                    }
                }
            }
        }
    }
}
