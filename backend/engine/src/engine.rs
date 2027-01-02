//! One thread owns the database and state.

mod planning;
mod preparation;
mod running;
mod sizing;
mod telemetry;

use crate::settings::Computer;
use crate::shared::doors::{self, Order};
use crate::shared::log::Log;
use crate::shared::{Result, database, history, now, seconds};
use crate::{bridge, execution, files, operations, queue, settings, submission};
use comsolq_engine::runs::command;
use comsolq_engine::schedule::{Decisions, Inputs};
use comsolq_shared::connection::{Listener, PULSE};
use comsolq_shared::queue::{Request as Queue, Timeline};
use comsolq_shared::settings::Request as Settings;
use comsolq_shared::work::Action;
use comsolq_shared::{Answer, Call, Request, State, work};
use preparation::{Finished, Pool, Prepared, Submission};
use rusqlite::Connection;
use std::path::Path;
use std::sync::mpsc::{RecvTimeoutError, Sender, SyncSender, TrySendError};
use std::time::{Duration, Instant};

pub(crate) use planning::preview;

#[derive(Default)]
struct Changes {
    pause: bool,
    machines: bool,
    jobs: bool,
    folders: bool,
    usage: bool,
}

impl Changes {
    fn attempt_changed(&mut self) {
        // A start or a return to waiting changes the device suffix in both views.
        self.jobs = true;
        self.folders = true;
    }

    fn any(&self) -> bool {
        self.pause || self.machines || self.jobs || self.folders || self.usage
    }
}

pub struct Engine {
    db: Connection,
    computer: Computer,
    python: settings::python::Inventory,
    recorder: telemetry::Recorder,
    journal: queue::watch::Journal,
    state: State,
    inputs: Inputs,
    workers: execution::Workers,
    hub: Option<bridge::Hub<Finished>>,
    delivery: operations::Delivery,
    sizing: sizing::Sizing,
    decisions: Decisions,
    pending: Vec<i64>,
    saving: bool,
    changed: Changes,
    watchers: Vec<(SyncSender<Answer>, bool)>,
    listeners: Vec<SyncSender<Answer>>,
    notice_due: bool,
    broadcast: Option<Box<State>>,
}

impl Engine {
    pub fn open(home: &Path) -> Result<Self> {
        let mut db = database::open(home)?;
        execution::check_mode(&db, command::replay_home()?.is_some())?;
        let computer = Computer::read()?;
        settings::register(&mut db, &computer)?;
        // Earlier test databases may still name the owner's job folder.
        if std::env::var_os("COMSOLQ_HOME").is_some() {
            #[cfg(windows)]
            let home = std::path::absolute(home)?;
            #[cfg(unix)]
            let home = home.canonicalize()?;
            let saved: String =
                db.query_row("SELECT job_folder FROM machine WHERE address IS NULL", [], |r| r.get(0))?;
            if !settings::isolated_folder(&home, Path::new(&saved)) {
                let folder = home.join("jobs");
                if !settings::isolated_folder(&home, &folder) {
                    return Err("Choose a safe job folder inside COMSOLQ_HOME.".into());
                }
                db.execute("UPDATE machine SET job_folder = ? WHERE address IS NULL", [folder.to_str()])?;
            }
        }
        if let Err(error) = files::recover(&db) {
            Log::of(home).write(&error.to_string());
        }
        let mut engine = Self::load(db, computer)?;
        engine.delivery.configure(home);
        Ok(engine)
    }

    fn load(db: Connection, computer: Computer) -> Result<Self> {
        execution::manifest::register(&db)?;
        files::track(&db)?;
        let mut state = State {
            experiment_version: 1,
            python_version: 1,
            retry_version: 1,
            folders: files::read(&db)?,
            ..State::default()
        };
        let recorder = telemetry::Recorder::load(&db, &mut state, now())?;
        let mut engine = Self {
            db,
            computer,
            python: settings::python::Inventory::default(),
            recorder,
            journal: queue::watch::Journal::default(),
            state,
            inputs: Inputs::default(),
            workers: execution::Workers::default(),
            hub: None,
            delivery: operations::Delivery::default(),
            sizing: sizing::Sizing::default(),
            decisions: Decisions::default(),
            pending: vec![],
            saving: false,
            changed: Changes { jobs: true, machines: true, ..Changes::default() },
            watchers: Vec::new(),
            listeners: Vec::new(),
            notice_due: false,
            broadcast: None,
        };
        engine.refresh()?;
        Ok(engine)
    }

    pub fn work(mut self, listener: Listener, log: &Log) -> Result<()> {
        let (updates, orders) = doors::open(listener, |_| Ok(()));
        bridge::lifecycle::recover(&self.db)?;
        self.hub = Some(bridge::Hub::new(updates.clone())?);
        self.changed.machines = true;
        self.refresh()?;
        let pool = Pool::new(updates);
        self.workers.recover(&self.db, pool.receiver())?;
        self.changed.usage = true;
        self.dispatch(&pool)?;
        if let Err(error) = self.save_manifest(&pool) {
            log.write(&error.to_string());
        }
        let mut expiry = Instant::now();
        let mut next_look = Instant::now() + PULSE;
        let mut buffered = None;
        loop {
            let wait = next_look.saturating_duration_since(Instant::now());
            if wait.is_zero() {
                if Instant::now() >= expiry {
                    if let Err(error) = files::expire(&mut self.db) {
                        log.write(&error.to_string());
                    }
                    if let Err(error) = self.save_manifest(&pool) {
                        log.write(&error.to_string());
                    }
                    expiry = Instant::now() + Duration::from_secs(60);
                }
                for id in std::mem::take(&mut self.pending) {
                    if let Err(error) = self.observe(&pool, id) {
                        log.write(&error.to_string());
                    }
                }
                if let Err(error) = self.pulse().and_then(|_| self.dispatch(&pool)) {
                    log.write(&error.to_string());
                }
                if let Err(error) = self.notify(&pool) {
                    log.write(&error.to_string());
                }
                if let Err(error) = self.recorder.save_due(&mut self.db, &mut self.state, now()) {
                    log.write(&format!("Could not save memory readings. {error}"));
                }
                let pulse = if self.workers.busy() { Duration::from_secs(1) } else { PULSE };
                next_look = Instant::now() + self.recorder.delay(&self.state, pulse);
                continue;
            }
            let result = match buffered.take().map_or_else(|| orders.recv_timeout(wait), Ok) {
                Ok(Order::Ask { call, answer, .. }) if call.request == Request::Quit => {
                    log.stopped_by(&call.who);
                    if let Err(error) = self.recorder.flush(&mut self.db, now()) {
                        log.write(&format!("Could not save memory readings. {error}"));
                    }
                    reply(answer, self.answer(call), log);
                    return Ok(());
                }
                Ok(order) => self.handle(order, &pool, log, |seen| {
                    buffered = orders.try_recv().ok();
                    next_run(&mut buffered, seen)
                }),
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => return self.recorder.flush(&mut self.db, now()),
            };
            if let Err(error) = result {
                log.write(&error.to_string());
            }
        }
    }

    fn notify(&mut self, pool: &Pool) -> Result<()> {
        if let Some(wake) = self.delivery.next(&self.db)?
            && let Err(error) = pool.wake(wake)
        {
            self.delivery.finish(&self.db, false)?;
            return Err(error);
        }
        Ok(())
    }

    fn handle(
        &mut self,
        order: Order<Finished>,
        pool: &Pool,
        log: &Log,
        mut more: impl FnMut(&[i64]) -> Option<i64>,
    ) -> Result<()> {
        match order {
            Order::Ask { call: Call { who, command, request: Request::Work(request) }, answer, intake }
                if crate::shared::preparation::needed(&request.action) =>
            {
                let submission = Submission { who, command, request, answer: answer.clone() };
                if let Err(error) = self.prepare(pool, submission, intake) {
                    reply(answer, Err(error), log);
                }
                return Ok(());
            }
            Order::Remote(update) => {
                if let Some(hub) = &mut self.hub {
                    self.changed.usage = true;
                    self.changed.machines |= hub.observe(&self.db, *update, log)?;
                }
            }
            Order::Finished(finished) => match *finished {
                Finished::Prepared(submission, result) => {
                    let answer = submission.answer.clone();
                    reply(answer, self.publish(submission, result), log);
                }
                Finished::Run(mut id) => {
                    // Each ready attempt gets one batch before any attempt gets a second turn.
                    let start = Instant::now();
                    let mut seen = [0; 32];
                    for i in 0..seen.len() {
                        seen[i] = id;
                        self.observe(pool, id)?;
                        if self.changed.jobs || i + 1 == seen.len() || start.elapsed() >= Duration::from_millis(10) {
                            break;
                        }
                        let Some(next) = more(&seen[..=i]) else { break };
                        id = next;
                    }
                }
                Finished::Size(result) => self.sized(*result, pool)?,
                Finished::Wake(sent) => {
                    self.delivery.finish(&self.db, sent)?;
                    if !sent {
                        log.write("Could not wake Codex. The message stays in the inbox. Retrying in one minute.");
                    }
                }
                Finished::Manifest(saved) => {
                    self.saving = false;
                    if let Err(error) = saved.acknowledge(&self.db) {
                        log.write(&error.to_string());
                    }
                    return self.save_manifest(pool);
                }
            },
            Order::Ask { call, answer, .. } => reply(answer, self.answer(call), log),
            Order::Watch { states } => {
                let reader = self.workers.live.subscribe(states)?;
                return self.watch(reader);
            }
            Order::Notify { states } => {
                if states.try_send(Answer::Notice).is_ok() {
                    self.listeners.push(states);
                }
                return Ok(());
            }
        }
        if self.changed.any() {
            self.dispatch(pool)?;
        }
        Ok(())
    }

    fn prepare(&mut self, pool: &Pool, submission: Submission, intake: crate::gateway::Intake) -> Result<()> {
        self.refresh()?;
        if matches!(submission.request.action, Action::Machine(_)) {
            let source: settings::Source = settings::resolve(&self.db, &submission.request)?;
            let local_owner = intake.origin.is_none() && submission.who == comsolq_shared::OWNER;
            return pool
                .prepare(submission, move || Ok(Prepared::Machine(Box::new(settings::prepare(source, local_owner)?))));
        }
        if matches!(submission.request.action, Action::Fetch { .. } | Action::Clean { .. }) {
            let source: files::Source = files::resolve_from(&self.db, &submission.request, intake.origin.as_ref())?;
            return pool.prepare(submission, move || Ok(Prepared::Files(Box::new(files::prepare(source)?))));
        }
        let machine = self.state.machines.iter().find(|m| m.address.is_none()).ok_or("No local computer.")?.clone();
        if matches!(submission.request.action, Action::Measure(work::Measure::File { .. })) {
            return self.measure_file(pool, submission, machine, intake);
        }
        let source = submission::resolve_from(&self.db, &submission.request, intake)?;
        pool.prepare(submission, move || Ok(Prepared::Submission(Box::new(submission::prepare(source, &machine)?))))
    }

    fn publish(&mut self, submission: Submission, result: std::result::Result<Prepared, String>) -> Result<Answer> {
        let Submission { who, command, request, .. } = submission;
        let by = history::By { who: &who, command: command.as_deref() };
        let before = self.db.total_changes();
        let report = match result? {
            Prepared::Submission(data) => {
                submission::commit(&mut self.db, by, &request, *data, &self.state, &self.inputs)?
            }
            Prepared::Files(data) => files::commit(&mut self.db, by, &request, *data)?,
            Prepared::Machine(data) => settings::commit(&mut self.db, by, &request, *data)?,
        };
        if !request.context.dry_run && self.db.total_changes() != before {
            match request.action {
                Action::Machine(_) => self.changed.machines = true,
                Action::Fetch { .. } | Action::Clean { .. } => self.changed.folders = true,
                Action::Submit(_) | Action::Again { .. } => {
                    self.changed.jobs = true;
                    self.changed.folders = true;
                }
                _ => {}
            }
        }
        Ok(Answer::Report(Box::new(report)))
    }

    fn operation(&mut self, by: history::By, request: &work::Request) -> Result<Answer> {
        self.refresh()?;
        let before = self.db.total_changes();
        let report = operations::act(
            &mut self.db,
            by,
            request,
            &self.state,
            &self.inputs,
            &mut self.delivery,
            &self.workers.live,
        )?;
        if !request.context.dry_run && self.db.total_changes() != before {
            // A receipt can mark an end message as read.
            self.changed.jobs = true;
            self.changed.machines |= matches!(request.action, Action::MachineCode { .. });
            self.changed.folders |= matches!(request.action, Action::Stop { .. } | Action::LinkExperiment { .. });
        }
        Ok(Answer::Report(Box::new(report)))
    }

    fn answer(&mut self, call: Call) -> Result<Answer> {
        let Call { who, command, request } = call;
        let by = history::By { who: &who, command: command.as_deref() };
        // Only this thread writes. Each write names the part to read again after commit.
        let (answer, changed) = match request {
            Request::State | Request::Watch | Request::Notify => {
                self.refresh()?;
                let mut snapshot = Box::new(self.state.clone());
                self.workers.live.apply(&mut snapshot);
                return Ok(Answer::State(snapshot));
            }
            Request::Queue(Queue::Pause { paused }) => {
                (queue::pause(&mut self.db, by, paused)?, &mut self.changed.pause)
            }
            Request::Queue(Queue::Timeline { offset }) => return queue::timeline::report(&self.db, offset),
            Request::Queue(Queue::TimelinePeriods) => return queue::timeline::periods(&self.db),
            Request::Queue(Queue::TimelineRange { from_ms, until_ms, offset }) => {
                return queue::timeline::range(&self.db, from_ms, until_ms, offset);
            }
            Request::Queue(Queue::Progress { scope, eta }) => {
                self.refresh()?;
                return queue::progress::report(&self.db, &self.state, &self.inputs, &scope, eta);
            }
            Request::Queue(Queue::Changes { project, after }) => {
                self.refresh()?;
                return self.journal.read(&self.db, &self.state, project.as_deref(), after.as_deref());
            }
            Request::Queue(Queue::ImportTimeline { source, timeline }) => {
                let (answer, page) = queue::timeline::import(&mut self.db, by, source, timeline)?;
                if let Some(page) = page {
                    self.update_history(page)?;
                    self.notice_due |= self.journal.record(&mut self.db, &self.state)?;
                    self.tell()?;
                }
                return Ok(answer);
            }
            Request::Files(request) => return files::act(&self.db, request),
            Request::Settings(Settings::Record { machine, recording }) => {
                (settings::recording::change(&mut self.db, by, &machine, recording)?, &mut self.changed.machines)
            }
            Request::Settings(Settings::Change { machine, change }) => {
                (settings::change(&mut self.db, by, &machine, &change)?, &mut self.changed.machines)
            }
            Request::Settings(Settings::Helper { machine, connect }) => {
                self.refresh()?;
                let target = self.state.machine(&machine).ok_or("Choose a registered helper.")?;
                let hub = self.hub.as_ref().ok_or("The queue has no helper connections.")?;
                let answer = hub.request(&mut self.db, by, target, connect)?;
                self.changed.machines = matches!(answer, Answer::Done { .. });
                return Ok(answer);
            }
            Request::Settings(Settings::QuitHelper { .. }) => return Ok(Answer::refused("This is the queue.")),
            Request::Undo { number, context } => return self.undo(by, number, &context),
            Request::Work(request) => return self.operation(by, &request),
            Request::Quit => return Ok(Answer::done("The engine stops.", None)),
        };
        if matches!(answer, Answer::Done { undo: Some(_), .. }) {
            *changed = true;
        }
        Ok(answer)
    }

    fn undo(&mut self, by: history::By, number: i64, context: &work::Context) -> Result<Answer> {
        let mut changed = None;
        let mut folders = false;
        let mut restored = files::Restored::default();
        let answer = history::undo(&mut self.db, by, number, context, |tx, kind, before| match kind {
            queue::KIND => {
                changed = Some(&mut self.changed.pause);
                queue::undo(tx, before)
            }
            settings::KIND => {
                changed = Some(&mut self.changed.machines);
                settings::undo(tx, before)
            }
            operations::KIND => {
                changed = Some(&mut self.changed.jobs);
                folders = before["removed"] == true;
                operations::undo(tx, before)
            }
            files::KIND => {
                changed = Some(&mut self.changed.folders);
                files::undo(tx, before, &mut restored, context.dry_run)
            }
            other => Err(format!("no page knows how to undo \"{other}\"").into()),
        })?;
        if let Some(changed) = changed
            && !context.dry_run
        {
            restored.commit();
            *changed = true;
            self.changed.folders |= folders;
        }
        Ok(answer)
    }

    fn update_history(&mut self, timeline: Timeline) -> Result<()> {
        // Runs enter history once and leave only on undo. Stage updates keep both totals cached.
        if self.state.run_counts.is_none() || self.state.timeline.total != timeline.total {
            let counts = queue::timeline::counts(&self.db)?;
            self.state.run_counts = Some(counts.all);
            self.state.project_counts = counts.projects;
        }
        self.state.timeline = timeline;
        Ok(())
    }

    /// A failed read stays pending. No watcher or command gets an old value.
    fn refresh(&mut self) -> Result<()> {
        if self.changed.jobs {
            self.workers.signal(&self.db)?;
            operations::alerts(&mut self.db)?;
            let queue = queue::read(&self.db)?;
            self.inputs = planning::inputs(&self.db)?;
            self.sizing.reload(&self.db)?;
            self.state.paused = queue.paused;
            self.state.projects = queue.projects;
            self.state.project_codes = settings::project_codes(&self.db)?;
            self.state.batches = queue.batches;
            self.state.jobs = queue.jobs;
            self.update_history(queue::timeline::page(&self.db, 0)?)?;
        } else if self.changed.pause {
            self.state.paused = queue::paused_by(&self.db)?.is_some();
        }
        if self.changed.folders {
            files::refresh(&self.db, &mut self.state.folders)?;
        }
        if self.changed.machines {
            self.state.machines = settings::read(&self.db, &self.computer)?;
            self.state.machine_codes = settings::machine_codes(&self.db)?;
            // A rename needs no job read. Keep names from removed computers and other queues.
            for run in &mut self.state.timeline.runs {
                if run.source.is_empty()
                    && let Some(machine) = self.state.machines.iter().find(|m| m.id == run.machine)
                {
                    run.machine_name.clone_from(&machine.name);
                    run.machine_cores = Some(machine.cores);
                    run.system = Some(machine.system.clone());
                }
            }
            if let Some(hub) = &mut self.hub {
                self.workers.set_links(hub.refresh(&self.db, &self.state.machines)?);
            }
        }
        self.state.now = seconds(now());
        if self.changed.any() {
            self.inputs.mesh_usage = self.sizing.sample();
            if let Some(hub) = &self.hub {
                self.workers.set_samples(hub.samples(&mut self.state.machines));
                hub.drain(&self.db, &mut self.state.machines)?;
            }
            self.workers.account(&mut self.state, &mut self.inputs, &self.computer);
            if let Some(hub) = &self.hub {
                self.python.refresh(&mut self.state, |id| hub.python_environments(id));
            }
            self.recorder.observe(&mut self.state);
            self.plan_with_sizing();
            self.workers.live.stages(&mut self.state);
            let recorded = self.journal.record(&mut self.db, &self.state)?;
            self.notice_due |= recorded || self.changed.jobs || self.changed.folders;
            self.changed = Changes::default();
        }
        Ok(())
    }

    fn pulse(&mut self) -> Result<()> {
        // CPU usage covers the time between samples, even when only a command will ask for it.
        self.computer.look();
        settings::update_usage(&mut self.state.machines, &self.computer);
        self.changed.usage = true;
        self.notice_due = true;
        self.tell()
    }

    fn watch(&mut self, states: SyncSender<Answer>) -> Result<()> {
        self.refresh()?;
        if states.try_send(Answer::State(Box::new(self.state.clone()))).is_ok() {
            // A new reader may have joined between a command and the next broadcast.
            let previous = self.broadcast.get_or_insert_with(|| Box::new(self.state.clone()));
            self.watchers.push((states, **previous != self.state));
        }
        Ok(())
    }

    fn tell_changes(&mut self) -> Result<()> {
        if self.changed.any() {
            self.tell()?;
        }
        Ok(())
    }

    /// A watcher that has not taken the last state yet is left out this time.
    fn tell(&mut self) -> Result<()> {
        if !self.watchers.is_empty() || !self.listeners.is_empty() {
            self.refresh()?;
        }
        // Each notice makes a waiting client issue a fresh query. Resource-only changes
        // go to windows immediately, while listeners still get the regular pulse.
        if std::mem::take(&mut self.notice_due) {
            self.listeners.retain(|tx| !matches!(tx.try_send(Answer::Notice), Err(TrySendError::Disconnected(_))));
        }
        if !self.watchers.is_empty() {
            let previous = self.broadcast.as_mut().expect("the first reader saved a snapshot");
            let pulse = comsolq_shared::updates::Pulse::between(previous, &self.state);
            self.watchers.retain_mut(|(watcher, reset)| {
                let answer = match &pulse {
                    Some(update) if !*reset => Answer::Pulse(Box::new(update.clone())),
                    _ => Answer::State(Box::new(self.state.clone())),
                };
                *reset = match watcher.try_send(answer) {
                    Ok(()) => false,
                    Err(TrySendError::Full(_)) => true,
                    Err(TrySendError::Disconnected(_)) => return false,
                };
                true
            });
            if self.watchers.is_empty() {
                self.broadcast = None;
            } else if let Some(update) = pulse {
                update.apply(previous);
            } else {
                **previous = self.state.clone();
            }
        }
        Ok(())
    }
}

// Leave commands and repeated attempts at the head of the queue.
fn next_run(buffered: &mut Option<Order<Finished>>, seen: &[i64]) -> Option<i64> {
    let Order::Finished(item) = buffered.as_ref()? else { return None };
    let Finished::Run(id) = **item else { return None };
    if seen.contains(&id) {
        return None;
    }
    *buffered = None;
    Some(id)
}

fn reply(answer: Sender<Answer>, result: Result<Answer>, log: &Log) {
    // Whoever asked may be gone by now.
    let _ = answer.send(result.unwrap_or_else(|error| {
        log.write(&error.to_string());
        Answer::refused(format!("The engine could not do that: {error}"))
    }));
}

#[cfg(test)]
mod tests;
