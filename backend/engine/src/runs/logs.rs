//! COMSOL writes solver events to the batch log. The Java script prints to the process output.
//! A new reader can reconstruct the same progress from both files after an engine restart.

use super::command::{BATCH_LOG, SCRIPT_LOG};
use comsolq_shared::queue::Param;
use serde::{Deserialize, Serialize};
use std::fs::File;
use std::io::{self, BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::Path;

pub(super) const PYTHON_MEMORY_ERROR: &str = "Python ran out of memory. See script.log.";
pub(super) const PYTHON_GROUP_ERROR: &str = "Python left child processes running. Wait for them before exiting.";

#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize)]
pub struct Model {
    pub params: Vec<Param>,
    pub studies: Vec<Study>,
    pub files: Vec<String>,
    pub gpu: bool,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub struct Study {
    pub tag: String,
    pub kind: String,
    pub steps: u32,
}

pub struct Logs {
    script: Tail,
    batch: Tail,
    pub progress: Progress,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct Progress {
    pub lines: u64,
    pub started: bool,
    /// Local operation percentages reset repeatedly before the first solve.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub modeling: Option<String>,
    pub done: u32,
    pub total: Option<u32>,
    pub elements: Option<u64>,
    pub unknowns: Option<u64>,
    pub peak_memory_mb: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cpu_seconds: Option<f64>,
    pub peak_reserved_mb: u64,
    pub first_solve_over: bool,
    pub iterations: u32,
    pub used_cudss: bool,
    pub on_disk: bool,
    pub config: Option<String>,
    pub all_done: bool,
    pub error: Option<String>,

    kind: String,
    model: Model,
    in_solver: bool,
    in_parameters: bool,
    in_iterations: bool,
    in_factorization: bool,
    next_error: bool,
    active: bool,
    ramp: bool,
    load_percent: u8,
    script_percent: Option<u8>,
    shown: Option<u8>,
    last_step_at: Option<(u32, f64)>,
}

impl Logs {
    pub fn new(kind: &str) -> Self {
        Self {
            script: Tail::default(),
            batch: Tail::default(),
            progress: Progress { kind: kind.into(), ..Default::default() },
        }
    }

    /// Returns true on a new line. Pass ended=true once the child has closed the logs.
    pub fn read(&mut self, folder: &Path, ended: bool) -> io::Result<bool> {
        let p = &mut self.progress;
        let batch = self.batch.read(&folder.join(BATCH_LOG), ended, |line| p.batch(line))?;
        let script = self.script.read(&folder.join(SCRIPT_LOG), ended, |line| p.script(line))?;
        Ok(batch || script)
    }

    /// Python writes a single stream. Ordinary script output has no COMSOL meaning.
    pub(super) fn read_python(&mut self, folder: &Path, ended: bool) -> io::Result<bool> {
        let p = &mut self.progress;
        self.script.read(&folder.join(SCRIPT_LOG), ended, |line| {
            p.started = true;
            p.lines += 1;
            if line == "COMSOLQ_COMPLETED" {
                p.all_done = true;
            } else if line == "COMSOLQ_UNFINISHED_CHILDREN" {
                p.error = Some(PYTHON_GROUP_ERROR.into());
            } else if line == "COMSOLQ_MEMORY_ERROR" {
                p.error = Some(PYTHON_MEMORY_ERROR.into());
            } else if let Some(text) = line.strip_prefix("COMSOLQ_PROGRESS ")
                && let Some(value @ 0..=100) = text.split_whitespace().next().and_then(|n| n.parse::<u8>().ok())
            {
                p.script_percent = p.script_percent.max(Some(value));
            }
        })
    }

    /// RunModel's "look" prints the model description without solving or printing ALL DONE.
    pub fn inspection(&self) -> Result<Model, String> {
        let p = &self.progress;
        if let Some(error) = &p.error {
            return Err(error.clone());
        }
        if p.model.studies.is_empty() {
            return Err("The model has no study to solve.".into());
        }
        if p.model.files.is_empty() {
            return Err("The model has no tables or exports.".into());
        }
        Ok(p.model.clone())
    }

    /// A good script is only the first check. After collection, also check the promised files.
    pub fn success(&self, params: &[Param]) -> Result<(), String> {
        let p = &self.progress;
        if let Some(error) = &p.error {
            return Err(error.clone());
        }
        if !p.all_done {
            return Err("The script did not print ALL DONE.".into());
        }
        self.check_config(params)
    }

    pub(super) fn check_config(&self, params: &[Param]) -> Result<(), String> {
        let config = self.progress.config.as_deref().ok_or("The script did not print [config].")?;
        let fields = config
            .strip_prefix('{')
            .and_then(|s| s.strip_suffix('}'))
            .or_else(|| config.strip_prefix('[').and_then(|s| s.strip_suffix(']')))
            .unwrap_or(config);
        for (name, value) in params {
            let entry = format!("{name}={value}");
            if !fields.match_indices(&entry).any(|(index, _)| {
                let before = fields[..index].trim_end();
                let after = fields[index + entry.len()..].trim_start();
                (before.is_empty() || before.ends_with(',')) && (after.is_empty() || after.starts_with(','))
            }) {
                return Err(format!("The script did not report {entry} in [config]."));
            }
        }
        Ok(())
    }
}

#[derive(Default)]
struct Tail {
    offset: u64,
    partial: Vec<u8>,
}

impl Tail {
    fn read(&mut self, path: &Path, ended: bool, mut accept: impl FnMut(&str)) -> io::Result<bool> {
        let mut file = match File::open(path) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound && self.offset == 0 => return Ok(false),
            Err(error) => return Err(error),
        };
        let size = file.metadata()?.len();
        if size < self.offset {
            return Err(io::Error::other(format!("{} was cut short.", path.display())));
        }
        if size == self.offset && !(ended && !self.partial.is_empty()) {
            return Ok(false);
        }
        file.seek(SeekFrom::Start(self.offset))?;
        let mut reader = BufReader::new(file.take(size - self.offset));
        let mut changed = false;
        loop {
            // A script can accidentally print a whole data set on one line.
            const LIMIT: usize = 1024 * 1024;
            let n =
                reader.by_ref().take((LIMIT + 1 - self.partial.len()) as u64).read_until(b'\n', &mut self.partial)?;
            self.offset += n as u64;
            if self.partial.len() > LIMIT {
                return Err(io::Error::other(format!("A line of {} is longer than 1 MB.", path.display())));
            }
            if self.partial.is_empty() || (!ended && !self.partial.ends_with(b"\n")) {
                break;
            }
            let text = String::from_utf8_lossy(&self.partial);
            accept(text.trim_start_matches('\u{feff}').trim_end());
            self.partial.clear();
            changed = true;
        }
        Ok(changed)
    }
}

/// A reported allocation failure. True identifies device memory, false system memory.
pub fn memory_failure(error: &str) -> Option<bool> {
    if error.contains("CUDA_ERROR_OUT_OF_MEMORY")
        || error.contains("CUDSS_STATUS_ALLOC_FAILED")
        || error.contains("cudaErrorMemoryAllocation")
    {
        return Some(true);
    }
    if error.contains("Out of memory") || error.contains("out of memory") || error.contains("OutOfMemoryError") {
        return Some(["GPU", "CUDA", "cuDSS", "device memory"].iter().any(|word| error.contains(word)));
    }
    None
}

impl Progress {
    pub(super) fn factorizing(&self) -> bool {
        self.in_factorization
    }

    fn script(&mut self, line: &str) {
        self.lines += 1;
        self.allocation_error(line);
        if matches!(line.trim(), "ALL DONE" | "ALL DONE GPU") {
            self.all_done = true;
            self.done = self.total.unwrap_or(self.done);
            self.active = false;
        } else if let Some(config) = line.strip_prefix("[config] ") {
            self.config = Some(config.trim().into());
        } else if let Some(n) = line.strip_prefix("[steps] ") {
            self.total = n.trim().parse().ok().filter(|&n| n > 0);
        } else if let Some(n) = line.strip_prefix("[elements] ") {
            self.elements = n.trim().parse().ok();
        } else if let Some(n) = line.strip_prefix("[percent] ") {
            if let Ok(value @ 0..=100) = n.trim().parse::<u8>() {
                self.script_percent = self.script_percent.max(Some(value));
            }
        } else if let Some((key, value)) = line.strip_prefix("[parameter] ").and_then(|s| s.split_once('=')) {
            self.model.params.push((key.into(), value.into()));
        } else if let Some(study) = line.strip_prefix("[study] ") {
            let parts: Vec<_> = study.split_whitespace().collect();
            if let [tag, kind @ ("sweep" | "load" | "eigen"), steps] = parts.as_slice()
                && let Ok(steps) = steps.parse()
            {
                self.model.studies.push(Study { tag: (*tag).into(), kind: (*kind).into(), steps });
            } else {
                self.error = Some(format!("Cannot read the study {study}."));
            }
        } else if let Some(name) = line.strip_prefix("[file] ") {
            self.model.files.push(name.into());
        } else if line == "[gpu] ok" {
            self.model.gpu = true;
        }
    }

    fn batch(&mut self, line: &str) {
        self.lines += 1;
        self.diagnose(line.trim());
        self.allocation_error(line);
        self.memory(line);
        let parameter = line.starts_with("Parameter ") && line.contains(" = ");
        if let Some(header) = line.strip_prefix("<---- ") {
            // COMSOL wraps long block titles. The closing arrow can be on another line.
            self.in_solver = header.split(" in ").next().is_some_and(|title| title.contains("Solver"));
            self.in_iterations = false;
            self.ramp = header.contains("Time-Dependent Solver");
            self.load_percent = 0;
            self.modeling = None;
            self.started |= self.in_solver;
            if self.in_solver && matches!(self.kind.as_str(), "load" | "eigen") {
                self.begin_step();
            }
        } else if self.in_solver && line.starts_with("Ended at ") {
            self.end_step();
            self.in_solver = false;
        } else if self.kind == "sweep" && self.in_solver && parameter && !self.in_parameters {
            // Several adjacent parameter names can describe a single frequency.
            self.begin_step();
        } else if self.kind == "images" && line.contains("Generating image") {
            self.begin_step();
        } else if line.starts_with("Continuation parameter ") && !line.starts_with("Continuation parameter stepsize") {
            self.ramp = true;
        } else if let Some((_, rest)) = line.split_once("Current Progress:") {
            if !self.started
                && let Some((_, operation)) = rest.split_once("% - ")
            {
                let label = match operation.trim() {
                    "Updating selections" => Some("Updating selections"),
                    "Form Union" => Some("Forming geometry"),
                    "Generating equations" => Some("Generating equations"),
                    op if op.starts_with("Compile Equations") => Some("Compiling equations"),
                    op if op.starts_with("Dependent Variables") => Some("Setting variables"),
                    op if op.contains("mesh") || op.contains("Mesh") => Some("Building the mesh"),
                    _ => None,
                };
                self.modeling = label.map(str::to_owned);
            }
            if let Some(pct) = first_number::<u8>(rest) {
                self.load_percent = self.load_percent.max(pct.min(100));
            }
        } else if line.starts_with("Iter ") {
            self.in_iterations = line.contains("SolEst");
        } else if self.in_iterations && line.starts_with(char::is_whitespace) {
            let mut fields = line.split_whitespace();
            if let Some(n) = fields.next().and_then(|n| n.parse::<u32>().ok())
                && fields.next().is_some_and(|v| v.parse::<f64>().is_ok())
            {
                self.iterations = self.iterations.max(n);
            }
        }
        self.in_parameters = parameter;
        self.used_cudss |= line.starts_with("Using cuDSS");
        self.on_disk |= line.contains("switching to out-of-core mode");
    }

    fn begin_step(&mut self) {
        self.end_step();
        self.started = true;
        self.active = true;
    }

    fn end_step(&mut self) {
        if self.active {
            self.done = self.done.saturating_add(1);
            self.first_solve_over = true;
            self.active = false;
        }
    }

    fn memory(&mut self, line: &str) {
        if let Some((_, value)) = line.split_once("degrees of freedom solved for:")
            && let Some(n) = first_number::<u64>(value)
            && n > self.unknowns.unwrap_or(0)
        {
            self.unknowns = Some(n);
            self.first_solve_over = false;
            self.in_factorization = false;
        } else if line.contains("Current Progress:") {
            let factorization = line.contains("Matrix factorization");
            self.first_solve_over |= self.in_factorization && !factorization;
            self.in_factorization = factorization;
        } else if let Some(rest) = line.strip_prefix("Memory: ") {
            let mut peak = rest.split_whitespace().map(|s| s.split_once('/')?.1.parse::<u64>().ok());
            self.peak_memory_mb = self.peak_memory_mb.max(peak.next().flatten().unwrap_or(0));
            // On the Mac this second number is address space, not reserved memory.
            if cfg!(windows) {
                self.peak_reserved_mb = self.peak_reserved_mb.max(peak.next().flatten().unwrap_or(0));
            }
        }
    }

    fn allocation_error(&mut self, line: &str) {
        if memory_failure(line).is_some_and(|gpu| gpu || self.error.is_none()) {
            self.error = Some(line.trim().into());
        }
    }

    fn diagnose(&mut self, line: &str) {
        if line == "Error running java class." {
            self.next_error = true;
        } else if self.next_error && !line.is_empty() {
            self.error = Some(format!("The script stopped: {line}"));
            self.next_error = false;
        } else if [
            "Failed to find a solution",
            "Returned solution is not converged",
            "Maximum number of Newton iterations",
        ]
        .iter()
        .any(|message| line.contains(message))
        {
            self.error = Some("The solver did not converge.".into());
        } else if line.starts_with("Error loading java class") || line.contains("access denied") {
            self.error.get_or_insert_with(|| line.into());
        }
    }

    /// Elapsed seconds exclude pauses. Only a successful file check may take progress to 100.
    pub fn percent(&mut self, elapsed: f64, usual: Option<f64>) -> Option<u8> {
        let percent = if self.all_done {
            Some(99)
        } else if self.script_percent.is_some() {
            self.script_percent
        } else if let Some(total) = self.total {
            let (done, at) = *self.last_step_at.get_or_insert((self.done, elapsed));
            if self.done != done {
                self.last_step_at = Some((self.done, elapsed));
            }
            let part = if !self.active {
                0.0
            } else if self.ramp {
                f64::from(self.load_percent) / 100.0
            } else if self.kind == "load" && self.in_solver && self.load_percent > 0 {
                // A stationary solver can print 100% before its closing "Ended at" line.
                f64::from(self.load_percent.min(99)) / 100.0
            } else if done == self.done && done > 0 && at > 0.0 {
                ((elapsed - at) * f64::from(done) / at).clamp(0.0, 0.9)
            } else {
                0.0
            };
            Some((100.0 * (f64::from(self.done) + part) / f64::from(total)) as u8)
        } else {
            usual.filter(|&s| s > 0.0).map(|s| (elapsed * 100.0 / s) as u8)
        };
        self.shown = self.shown.max(percent.map(|p| p.min(99)));
        self.shown
    }
}

fn first_number<T: std::str::FromStr>(value: &str) -> Option<T> {
    value.split_whitespace().next()?.trim_end_matches(['.', ',']).parse().ok()
}

#[cfg(test)]
#[path = "log_tests.rs"]
mod tests;
