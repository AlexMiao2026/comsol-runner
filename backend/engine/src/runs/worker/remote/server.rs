//! The first saved controls authorize one start. Later connections only recover that attempt.
use super::journal::Journal;
use super::{Batch, Control, Order, Prepared, Read, Record, Update, check_key, command, files, paths};
use crate::relay::Peer;
use crate::runs::transfer::{self, Transfers};
use crate::runs::worker::{self, Requests, RunError, check_folder, ensure_folder, open_regular};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;
use std::collections::HashMap;
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;

#[derive(Clone)]
pub struct Server(Arc<Helper>);

struct Helper {
    root: PathBuf,
    comsol: PathBuf,
    replay: bool,
    transfers: Transfers,
    attempts: Mutex<HashMap<String, Arc<Mutex<Attempt>>>>,
    lock: Arc<File>,
}

#[derive(Default, Serialize, Deserialize)]
struct Saved {
    serial: u64,
    requests: Requests,
}

struct Attempt {
    log_folder: Option<PathBuf>,
    order: Order,
    dir: PathBuf,
    journal: Arc<Mutex<Journal>>,
    saved: Saved,
    controls: Option<mpsc::Sender<Control>>,
    upload: Option<String>,
    download: Option<String>,
}

fn save(dir: &Path, name: &str, data: &impl Serialize) -> io::Result<()> {
    check_folder(dir)?;
    let mut file = tempfile::NamedTempFile::new_in(dir)?;
    serde_json::to_writer(&mut file, data)?;
    file.as_file().sync_all()?;
    let to = dir.join(name);
    if name == "controls.json" && paths::exists(&to)? {
        file.persist(to)?;
    } else {
        file.persist_noclobber(to)?;
    }
    Ok(())
}

fn load<T: DeserializeOwned>(dir: &Path, name: &str) -> io::Result<T> {
    check_folder(dir)?;
    let file = open_regular(&dir.join(name))?;
    if file.metadata()?.len() > 16 * 1024 * 1024 {
        return Err(io::Error::other("The saved attempt is too large."));
    }
    Ok(serde_json::from_reader(io::BufReader::new(file))?)
}

impl Server {
    pub fn idle(&self) -> bool {
        self.0.attempts.lock().unwrap().is_empty()
    }

    /// Supply only local, owner-approved paths. A missing installation still
    /// allows recovery and collection, never a new launch.
    pub fn new(folder: PathBuf, comsol: PathBuf, transfers: Transfers) -> Result<Self, String> {
        Self::open(folder, comsol, transfers).map_err(|e| e.to_string())
    }

    fn open(folder: PathBuf, comsol: PathBuf, transfers: Transfers) -> io::Result<Self> {
        let home = command::replay_home()?;
        if let Some(home) = &home {
            let parent = folder
                .ancestors()
                .find(|dir| dir.exists())
                .ok_or_else(|| io::Error::other("Missing helper folder."))?;
            check_folder(parent)?;
            if !parent.canonicalize()?.starts_with(home) {
                return Err(io::Error::other("The helper's replay folder must be inside COMSOLQ_HOME."));
            }
        }
        let root = folder.join(".remote");
        ensure_folder(&root)?;
        let guard = root.join("helper.lock");
        if !paths::exists(&guard)? {
            File::create_new(&guard)?;
        }
        let lock = Arc::new(open_regular(&guard)?);
        lock.try_lock().map_err(|_| io::Error::other("Another helper owns this job folder."))?;
        let replay = home.is_some();
        if paths::exists(&root.join("mode.json"))? {
            if load::<bool>(&root, "mode.json")? != replay {
                return Err(io::Error::other("Use separate helper folders for replay and real jobs."));
            }
        } else {
            save(&root, "mode.json", &replay)?;
        }
        let helper = Helper { root, comsol, replay, transfers, attempts: Mutex::default(), lock };
        for item in fs::read_dir(&helper.root)? {
            let item = item?;
            let key = item.file_name().to_string_lossy().into_owned();
            if check_key(&key).is_err() {
                continue;
            }
            let dir = item.path();
            check_folder(&dir)?;
            if paths::exists(&dir.join("controls.json"))? && !paths::exists(&dir.join("receipt.json"))? {
                let order: Order = load(&dir, "order.json")?;
                if order.key != key || order.replay != replay {
                    return Err(io::Error::other("The helper's saved attempt does not match this folder."));
                }
                let mut attempt = Attempt::open(dir, order)?;
                if !attempt.journal.lock().unwrap().finished {
                    attempt.attach(&helper, true)?;
                }
                helper.attempts.lock().unwrap().insert(key, Arc::new(Mutex::new(attempt)));
            }
        }
        Ok(Self(Arc::new(helper)))
    }

    pub fn handle(&self, peer: &Peer, method: &str, body: Value) -> Result<Value, String> {
        if peer.replay() != self.0.replay {
            return Err("The connection and helper use different modes.".into());
        }
        self.0.handle(method, body).map_err(|e| e.to_string())
    }
}

impl Helper {
    fn handle(&self, method: &str, body: Value) -> io::Result<Value> {
        match method {
            "worker.prepare" => {
                let (order, known, identity): (Order, bool, Option<(u32, u64)>) = serde_json::from_value(body)?;
                Ok(serde_json::to_value(self.prepare(order, known, identity)?)?)
            }
            "worker.read" => {
                let read: Read = serde_json::from_value(body)?;
                let attempt = self.attempt(&read.key)?;
                Ok(serde_json::to_value(attempt.lock().unwrap().read(self, read)?)?)
            }
            "worker.ack" => {
                let (key, sequence): (String, u64) = serde_json::from_value(body)?;
                check_key(&key)?;
                let dir = self.root.join(&key);
                check_folder(&dir)?;
                if paths::exists(&dir.join("receipt.json"))? {
                    if load::<u64>(&dir, "receipt.json")? != sequence {
                        return Err(io::Error::other("The receipt does not match."));
                    }
                } else {
                    let attempt = self.attempt(&key)?;
                    attempt.lock().unwrap().ack(self, sequence)?;
                    self.attempts.lock().unwrap().remove(&key);
                }
                // Keep the receipt to block delayed launches and allow cleanup retries after a lost reply.
                for name in ["events.jsonl", "controls.json", "order.json"] {
                    let path = dir.join(name);
                    if paths::exists(&path)? {
                        fs::remove_file(path)?;
                    }
                }
                Ok(Value::Null)
            }
            _ => Err(io::Error::other("Unknown worker request.")),
        }
    }

    fn attempt(&self, key: &str) -> io::Result<Arc<Mutex<Attempt>>> {
        check_key(key)?;
        self.attempts.lock().unwrap().get(key).cloned().ok_or_else(|| io::Error::other("Unknown attempt."))
    }

    fn prepare(&self, order: Order, known: bool, identity: Option<(u32, u64)>) -> io::Result<Prepared> {
        check_key(&order.key)?;
        if order.replay != self.replay {
            return Err(io::Error::other("The job and helper use different modes."));
        }
        let dir = self.root.join(&order.key);
        let spec = order.local(&dir, &self.comsol)?;
        let mut attempts = self.attempts.lock().unwrap();
        let attempt = if let Some(attempt) = attempts.get(&order.key) {
            attempt.clone()
        } else {
            if known || identity.is_some() {
                return Err(io::Error::other("The saved attempt is missing. It will not be started again."));
            }
            if !self.replay && spec.python.is_none() {
                let program = if cfg!(windows) { "bin/win64/comsolbatch.exe" } else { "bin/comsol" };
                if !self.comsol.is_absolute() || !self.comsol.join(program).is_file() {
                    return Err(io::Error::other("Set the COMSOL installation on this helper before starting a job."));
                }
            }
            ensure_folder(&dir)?;
            if paths::exists(&dir.join("receipt.json"))? || paths::exists(&dir.join("controls.json"))? {
                return Err(io::Error::other("This attempt has already run."));
            }
            if !paths::exists(&dir.join("order.json"))? {
                save(&dir, "order.json", &order)?;
            }
            let saved = load(&dir, "order.json")?;
            let attempt = Arc::new(Mutex::new(Attempt::open(dir, saved)?));
            attempts.insert(order.key.clone(), attempt.clone());
            attempt
        };
        drop(attempts);
        let mut state = attempt.lock().unwrap();
        if order != state.order {
            return Err(io::Error::other("The job or its inputs changed for this attempt."));
        }
        if identity.is_some() && state.journal.lock().unwrap().identity != identity {
            return Err(io::Error::other("The saved process does not match this attempt."));
        }
        if state.saved.serial == 0
            && !spec.folder.try_exists()?
            && state.upload.is_none()
            && !self.reuse_inputs(&order, &spec.folder)?
        {
            state.upload = Some(self.transfers.incoming(&spec.folder, order.inputs).map_err(io::Error::other)?);
        }
        Ok(Prepared { upload: state.upload.clone(), serial: state.saved.serial })
    }

    fn reuse_inputs(&self, order: &Order, destination: &Path) -> io::Result<bool> {
        if order.python.is_none() {
            return Ok(false);
        }
        let base = paths::base_job(&order.id)?;
        let sibling = self.attempts.lock().unwrap().values().find_map(|entry| {
            let attempt = entry.try_lock().ok()?;
            (attempt.saved.serial > 0
                && attempt.order.python.is_some()
                && paths::base_job(&attempt.order.id).ok() == Some(base)
                && attempt.order.inputs == order.inputs)
                .then(|| attempt.dir.join(base))
        });
        // A receipt may release the source at any time. Fall back to the normal
        // upload if it disappears or its contents no longer match the manifest.
        Ok(sibling.is_some_and(|source| transfer::copy_verified(&source, destination, &order.inputs).is_ok()))
    }
}

impl Attempt {
    fn open(dir: PathBuf, order: Order) -> io::Result<Self> {
        let journal = Journal::open(&dir)?;
        let saved =
            if paths::exists(&dir.join("controls.json"))? { load(&dir, "controls.json")? } else { Saved::default() };
        Ok(Self {
            log_folder: None,
            order,
            dir,
            journal: Arc::new(Mutex::new(journal)),
            saved,
            controls: None,
            upload: None,
            download: None,
        })
    }

    fn attach(&mut self, helper: &Helper, resume: bool) -> io::Result<()> {
        if let Err(error) = self.spawn(helper, resume) {
            let reason = format!("Cannot start a helper worker. {error}");
            let mut journal = self.journal.lock().unwrap();
            if resume {
                journal.detached = Some(reason);
            } else {
                journal.append(Update::outcome(Err(RunError::BeforeLaunch(reason))))?;
            }
        }
        Ok(())
    }

    fn spawn(&mut self, helper: &Helper, resume: bool) -> io::Result<()> {
        let mut spec = self.order.local(&self.dir, &helper.comsol)?;
        self.log_folder = Some(spec.work.clone());
        let (tx, rx) = mpsc::channel();
        let requests = &self.saved.requests;
        spec.keep_model = requests.keep;
        if resume {
            spec.resume = Some(self.journal.lock().unwrap().identity.unwrap_or_default());
        }
        for control in [
            requests.stop.then_some(Control::Stop),
            requests.kill.then_some(Control::Kill),
            requests.cap.filter(|_| !resume).map(Control::Cap),
            requests.freeze.map(Control::Freeze),
        ]
        .into_iter()
        .flatten()
        {
            tx.send(control).unwrap();
        }
        self.controls = Some(tx);
        // Leave the child for recovery. Detaching on shutdown must not record a failure.
        let journal = Arc::downgrade(&self.journal);
        let guard = helper.lock.clone();
        let inputs = self.order.inputs.clone();
        thread::Builder::new().name(spec.id.clone()).spawn(move || {
            let _guard = guard;
            let solve = || {
                if !resume {
                    if spec.python.is_some() {
                        ensure_folder(&spec.category("other")).map_err(|e| RunError::BeforeLaunch(e.to_string()))?;
                    }
                    for name in ["logs", "results", "model"] {
                        ensure_folder(&spec.folder.join(name)).map_err(|e| RunError::BeforeLaunch(e.to_string()))?;
                    }
                    if files::inputs(&spec).map_err(|e| RunError::BeforeLaunch(e.to_string()))? != inputs {
                        return Err(RunError::BeforeLaunch("The staged files do not match the job.".into()));
                    }
                }
                worker::run_checked(spec, rx, |event| {
                    journal.upgrade().is_some_and(|j| j.lock().unwrap().append(Update::Event(event)).is_ok())
                })
            };
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(solve))
                .unwrap_or_else(|_| Err(RunError::Unconfirmed("The helper worker stopped unexpectedly.".into())));
            if let Some(journal) = journal.upgrade() {
                let mut journal = journal.lock().unwrap();
                match Update::outcome(result) {
                    Update::Unconfirmed { reason, .. } => journal.detached = Some(reason),
                    end => {
                        if let Err(error) = journal.append(end) {
                            eprintln!("Cannot save the end of the run. {error}");
                        }
                    }
                }
            }
        })?;
        Ok(())
    }

    fn read(&mut self, helper: &Helper, read: Read) -> io::Result<Batch> {
        let mut journal = self.journal.lock().unwrap();
        let records = journal.read(read.after)?;
        let finished = journal.finished;
        drop(journal);
        if let Some(Record { update: Update::End(end), .. }) = records.last()
            && self.download.is_none()
        {
            let spec = self.order.local(&self.dir, &helper.comsol)?;
            // Collection moved the logs before the potentially large result download.
            self.log_folder = Some(spec.category("logs"));
            let list = files::outputs(&spec, end)?;
            if !list.is_empty() {
                self.download = Some(helper.transfers.outgoing(&spec.folder, list).map_err(io::Error::other)?);
            }
        }
        let changed = !finished && read.serial > self.saved.serial;
        let first = self.saved.serial == 0;
        if changed {
            if first {
                let spec = self.order.local(&self.dir, &helper.comsol)?;
                check_folder(&spec.folder)?;
                if let Some(token) = self.upload.take() {
                    helper.transfers.revoke(&token);
                }
            }
            let mut requests = self.saved.requests.clone();
            for control in &read.controls {
                requests.push(control.clone());
            }
            let saved = Saved { serial: read.serial, requests };
            save(&self.dir, "controls.json", &saved)?;
            self.saved = saved;
        }
        // Commit an escalation before rejoining. A failed save must leave the previous reason intact.
        let detached = self.journal.lock().unwrap().detached.take();
        if let Some(reason) = detached {
            self.attach(helper, true)?;
            return Err(io::Error::other(reason));
        }
        if changed {
            if first {
                self.attach(helper, false)?;
            } else if let Some(tx) = &self.controls {
                for control in read.controls {
                    // A closed channel can mean the worker is saving its terminal record.
                    let _ = tx.send(control);
                }
            }
        }
        let logs = self.log_folder.as_deref().map(|folder| super::tails::read(folder, read.logs)).unwrap_or_default();
        Ok(Batch { records, logs, download: self.download.clone() })
    }

    fn ack(&mut self, helper: &Helper, sequence: u64) -> io::Result<()> {
        let mut journal = self.journal.lock().unwrap();
        if !journal.finished || sequence != journal.count() {
            return Err(io::Error::other("Only the last event can release this attempt."));
        }
        let mut last = journal.read(sequence - 1)?;
        let Some(Record { update: Update::End(end), .. }) = last.pop() else {
            return Err(io::Error::other("The final event is missing."));
        };
        let spec = self.order.local(&self.dir, &helper.comsol)?;
        if let Some(token) = self.download.take() {
            helper.transfers.revoke(&token);
        }
        files::remove(&spec.folder, &files::outputs(&spec, &end)?)?;
        files::remove(&spec.folder, &self.order.inputs)?;
        save(&self.dir, "receipt.json", &sequence)?;
        Ok(())
    }
}

#[test]
fn matching_python_batch_inputs_are_private_and_a_bad_copy_needs_an_upload() -> Result<(), Box<dyn std::error::Error>> {
    let root = tempfile::tempdir_in(command::replay_home()?.unwrap_or_else(std::env::temp_dir))?;
    let spec = super::tests::python_job(root.path())?;
    let helper = root.path().canonicalize()?.join("helper");
    let server = Server::new(helper, PathBuf::new(), Transfers::default())?;
    let order = Order::from_spec(&spec)?;
    let key = order.key.clone();
    assert!(server.0.prepare(order, false, None)?.upload.is_some());
    let first = server.0.attempt(&key)?;
    let mut first = first.lock().unwrap();
    let source = first.dir.join("J2");
    transfer::copy_verified(&spec.folder, &source, &first.order.inputs)?;
    first.saved.serial = 1;
    drop(first);
    let mut next = Order::from_spec(&spec)?;
    next.id = "J2.4".into();
    next.key = "A".repeat(32);
    let destination = server.0.root.join(&next.key).join("J2");
    assert!(server.0.prepare(next, false, None)?.upload.is_none());
    fs::write(source.join("original").join("input.csv"), "000")?;
    assert_eq!(fs::read_to_string(destination.join("original").join("input.csv"))?, "999");

    let mut third = Order::from_spec(&spec)?;
    third.id = "J2.5".into();
    third.key = "B".repeat(32);
    let pending = server.0.root.join(&third.key).join("J2");
    assert!(server.0.prepare(third, false, None)?.upload.is_some());
    assert!(!pending.exists());
    Ok(())
}
