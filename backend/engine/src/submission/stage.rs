use super::{
    batch::{Item, Project},
    check::{self, Settings},
};
use crate::gateway::Intake;
use crate::shared::Result;
use comsolq_engine::runs::{
    command::{Comsol, Invocation, RUN_MODEL, SCRIPT_LOG},
    logs::{Logs, Model},
    transfer,
    worker::{check_folder, ensure_folder, open_regular},
};
use comsolq_shared::{experiment::ExperimentSpec, python::PythonJob, settings::Machine};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs::{self, File},
    io::{Read, Write},
    path::{Path, PathBuf},
};
use tempfile::TempDir;

pub struct Original {
    pub name: String,
    pub source: PathBuf,
    pub hash: String,
    pub bytes: u64,
}

pub struct Script {
    pub name: String,
    pub class: String,
    pub settings: Settings,
    pub classes: Vec<(String, u64)>,
}

pub struct Run {
    pub experiment: Option<(ExperimentSpec, String)>,
    pub target: Option<String>,
    pub script: usize,
    pub params: String,
    pub setup: String,
    pub fingerprint: String,
    pub previous: Option<String>,
    pub keep: bool,
}

pub struct Batch {
    pub project: Project,
    pub machine: String,
    pub folder: TempDir,
    pub originals: BTreeMap<String, Original>,
    pub scripts: Vec<Script>,
    pub runs: Vec<Run>,
}

pub(crate) fn leaf(path: &Path) -> Result<&str> {
    let name = path.file_name().and_then(|n| n.to_str()).ok_or("Expected a Unicode file name.")?;
    check::file_name(name)?;
    Ok(name)
}

fn snapshot(batch: &mut Batch, item: &Item, input: &Path, intake: &Intake) -> Result<String> {
    let name = leaf(input)?;
    let saved = item
        .originals
        .as_ref()
        .map(|files| files.get(name).ok_or_else(|| format!("No saved input named {name}.")))
        .transpose()?;
    let expected = saved.map(|file| &file.hash);
    let (mut path, source) = if let Some(saved) = saved {
        (saved.path.clone(), &*saved.source)
    } else {
        let captured = intake.snapshot.as_ref().ok_or("Missing submission inputs.")?;
        let source = captured.sources.get(name).ok_or_else(|| format!("Missing input {name}."))?;
        (captured.root().join("input").join(name), Path::new(source))
    };
    let key = name.to_lowercase();
    if let Some(prior) = batch.originals.get(&key) {
        if prior.name != name || prior.source != source || expected.is_some_and(|hash| *hash != prior.hash) {
            return Err(format!("Two inputs have the name {name}. Give them different names.").into());
        }
        return Ok(prior.hash.clone());
    }
    let restored;
    if let Some(saved) = saved.filter(|file| file.cleaned) {
        if batch.project.root.starts_with("helper:") {
            let origin = intake
                .origin
                .as_ref()
                .filter(|o| batch.project.root.starts_with(&format!("helper:{}:", o.machine)))
                .ok_or("Run again from the original computer and project to restore the cleaned inputs.")?;
            restored = origin.restore(source, name, &saved.hash)?;
            path = restored.path().join("input").join(name);
        } else {
            path = source.to_owned();
        }
    }
    if !path.is_absolute() || !path.symlink_metadata().is_ok_and(|m| m.is_file()) {
        return Err(format!("Cannot find a regular input file at {}.", path.display()).into());
    }
    check_folder(path.parent().ok_or("Missing input folder.")?)?;
    let mut reader = open_regular(&path)?;
    let mut output = File::create_new(batch.folder.path().join("original").join(name))?;
    let mut hash = Sha256::new();
    let mut buf = vec![0_u8; 128 * 1024];
    let mut bytes = 0;
    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        output.write_all(&buf[..n])?;
        hash.update(&buf[..n]);
        bytes += n as u64;
    }
    output.sync_all()?;
    let hash = format!("{:x}", hash.finalize());
    if expected.is_some_and(|old| *old != hash) {
        return Err(format!("{name} changed since the earlier submission. Submit it as new work.").into());
    }
    batch.originals.insert(key, Original { name: name.into(), source: source.into(), bytes, hash: hash.clone() });
    Ok(hash)
}

fn invoke(call: Invocation) -> Result<()> {
    let path = call.folder.join(SCRIPT_LOG);
    let output = File::create(&path)?;
    let status = call
        .command()
        .stdout(output.try_clone()?)
        .stderr(output)
        .status()
        .map_err(|err| format!("Cannot start {}. {err}", call.program.display()))?;
    if !status.success() {
        let mut message = Vec::new();
        File::open(path)?.take(2048).read_to_end(&mut message)?;
        return Err(format!("COMSOL ended with {status}. {}", String::from_utf8_lossy(&message).trim()).into());
    }
    Ok(())
}

fn compile(comsol: &Comsol, folder: &Path, file: &str) -> Result<()> {
    invoke(comsol.compile(folder, file)?)?;
    let class = folder.join(file).with_extension("class");
    if !class.is_file() {
        let mut message = Vec::new();
        File::open(folder.join(SCRIPT_LOG))?.take(2048).read_to_end(&mut message)?;
        return Err(format!("{file} did not compile. {}", String::from_utf8_lossy(&message).trim()).into());
    }
    Ok(())
}

struct Compiler {
    comsol: Comsol,
    folder: TempDir,
    models: HashMap<PathBuf, Model>,
    scripts: HashMap<(PathBuf, Option<String>), usize>,
}

impl Compiler {
    fn inspect(&mut self, file: &Path) -> Result<&Model> {
        if !self.models.contains_key(file) {
            let folder = self.folder.path();
            if self.models.is_empty() {
                fs::write(folder.join("RunModel.java"), RUN_MODEL)?;
                compile(&self.comsol, folder, "RunModel.java")?;
            }
            let view = tempfile::tempdir_in(folder)?;
            let dir = view.path();
            let name = leaf(file)?;
            fs::copy(folder.join("RunModel.class"), dir.join("RunModel.class"))?;
            // COMSOL opens only the snapshot, even if the original model is being edited.
            fs::hard_link(file, dir.join(name)).or_else(|_| fs::copy(file, dir.join(name)).map(|_| ()))?;
            invoke(self.comsol.inspect(dir, name)?)?;
            let mut logs = Logs::new("");
            logs.read(dir, true)?;
            self.models.insert(file.into(), logs.inspection()?);
        }
        Ok(&self.models[file])
    }

    fn load(&mut self, batch: &mut Batch, item: &Item, intake: &Intake) -> Result<usize> {
        let key = (item.file.clone(), item.study.clone());
        if let Some(index) = self.scripts.get(&key) {
            return Ok(*index);
        }
        let name = leaf(&item.file)?;
        let original = batch.folder.path().join("original");
        let path = original.join(name);
        let index = batch.scripts.len();
        let work = self.folder.path().join(index.to_string());
        fs::create_dir(&work)?;
        let (class, settings) = if let Some(class) = name.strip_suffix(".java") {
            if item.study.is_some() {
                return Err("Use --study only for a model file.".into());
            }
            let mut settings = check::script(&fs::read_to_string(&path)?, class)?;
            let mut seen = HashSet::new();
            let mut helpers = Vec::new();
            for input in &settings.inputs {
                let source = path_relative_to(&item.file, input)?;
                let filename = leaf(&source)?;
                if !seen.insert(filename.to_lowercase()) || filename.eq_ignore_ascii_case(name) {
                    return Err(format!("Two inputs have the name {filename}.").into());
                }
                snapshot(batch, item, &source, intake)?;
                if filename.ends_with(".java") {
                    fs::copy(original.join(filename), work.join(filename))?;
                    helpers.push(filename.to_owned());
                }
            }
            for helper in helpers {
                check::helper(&fs::read_to_string(work.join(&helper))?, &mut settings)?;
                compile(&self.comsol, &work, &helper)?;
            }
            settings.validate(&item.params, item.keep)?;
            fs::copy(path, work.join(name))?;
            compile(&self.comsol, &work, name)?;
            (format!("{class}.class"), settings)
        } else if name.ends_with(".mph") {
            let settings = check::model(self.inspect(&path)?, item.study.as_deref())?;
            fs::copy(self.folder.path().join("RunModel.class"), work.join("RunModel.class"))?;
            ("RunModel.class".to_owned(), settings)
        } else {
            return Err("Give a .java script or a .mph model.".into());
        };
        let mut classes = Vec::new();
        for entry in fs::read_dir(&work)? {
            let entry = entry?;
            if entry.file_type()?.is_file() && entry.path().extension().is_some_and(|s| s == "class") {
                let name = entry.file_name().into_string().map_err(|_| "Invalid class file name.")?;
                classes.push((name, entry.metadata()?.len()));
            }
        }
        batch.scripts.push(Script { name: name.into(), class, settings, classes });
        self.scripts.insert(key, index);
        Ok(index)
    }
}

pub(crate) fn path_relative_to(script: &Path, input: &str) -> Result<PathBuf> {
    if Path::new(input).has_root() || input.contains(':') {
        return Err("Use a path relative to the script after //RUN in.".into());
    }
    Ok(script.parent().ok_or("The script needs a folder.")?.join(input))
}

fn stage_python(batch: &mut Batch, item: &Item, options: &PythonJob, intake: &Intake) -> Result<usize> {
    let name = leaf(&item.file)?;
    let source = fs::read_to_string(batch.folder.path().join("original").join(name))?;
    let settings = check::python(&source, name, options)?;
    for input in &settings.inputs {
        snapshot(batch, item, &path_relative_to(&item.file, input)?, intake)?;
    }
    let index = batch.scripts.len();
    batch.scripts.push(Script { name: name.into(), class: name.into(), settings, classes: vec![] });
    Ok(index)
}

pub(super) fn digest(value: impl serde::Serialize) -> Result<String> {
    Ok(format!("{:x}", Sha256::digest(serde_json::to_vec(&value)?)))
}

/// Use the same scientific inputs for a new submission and for an explicitly mapped archived run.
pub(crate) fn input_signature(
    script: &str,
    study: Option<&str>,
    params: &BTreeMap<&str, &str>,
    files: &BTreeMap<&str, &str>,
    python: Option<&PythonJob>,
) -> Result<String> {
    match python {
        Some(job) => digest((script, job, params, files)),
        None => digest((script, study, params, files)),
    }
}

pub fn prepare(project: Project, machine: &Machine, items: Vec<Item>, intake: &Intake) -> Result<Batch> {
    if machine.address.is_some() || !Path::new(&machine.folder).is_absolute() {
        return Err("Set the local job folder first.".into());
    }
    ensure_folder(Path::new(&machine.folder))?;
    let folder = tempfile::Builder::new().prefix(".submit-").tempdir_in(&machine.folder)?;
    for category in
        ["original", "other", "ready", "ready/original", "ready/other", "ready/results", "ready/logs", "ready/model"]
    {
        fs::create_dir(folder.path().join(category))?;
    }
    let mut compiler = if items.iter().any(|item| item.python.is_none()) {
        Some(Compiler {
            comsol: Comsol::new(Path::new(&machine.comsol))?,
            folder: tempfile::tempdir_in(&machine.folder)?,
            models: HashMap::new(),
            scripts: HashMap::new(),
        })
    } else {
        None
    };
    let mut python_scripts = HashMap::new();
    let mut batch = Batch {
        project,
        folder,
        machine: intake.origin.as_ref().map_or_else(|| machine.id.clone(), |o| o.machine.clone()),
        originals: BTreeMap::new(),
        scripts: Vec::new(),
        runs: Vec::new(),
    };
    let identity = batch.project.identity();
    for item in items {
        let primary = snapshot(&mut batch, &item, &item.file, intake)?;
        let index = if let Some(options) = &item.python {
            if let Some(&index) = python_scripts.get(&item.file) {
                index
            } else {
                let index = stage_python(&mut batch, &item, options, intake)
                    .map_err(|e| format!("{}: {e}", item.file.display()))?;
                python_scripts.insert(item.file.clone(), index);
                index
            }
        } else {
            compiler
                .as_mut()
                .ok_or("Missing COMSOL compiler.")?
                .load(&mut batch, &item, intake)
                .map_err(|e| format!("{}: {e}", item.file.display()))?
        };
        let script = &batch.scripts[index];
        script.settings.validate(&item.params, item.keep)?;
        let mut files = BTreeMap::new();
        files.insert(script.name.as_str(), primary.as_str());
        for file in &script.settings.inputs {
            let name = leaf(Path::new(file))?;
            files.insert(name, batch.originals[&name.to_lowercase()].hash.as_str());
        }
        let sorted = item.params.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect::<BTreeMap<_, _>>();
        // The scientific inputs must agree on both hosts, even when the project roots differ.
        let python = script.settings.python.as_ref();
        let experiment = if let Some(spec) = item.experiment {
            Some((spec, input_signature(&script.name, script.settings.study.as_deref(), &sorted, &files, python)?))
        } else {
            None
        };
        let (setup, fingerprint) = if let Some(job) = python {
            let setup = digest((&identity, &script.name, job, sorted))?;
            let fingerprint = digest((&setup, files))?;
            (setup, fingerprint)
        } else {
            let setup = digest((&identity, &script.name, &script.settings.study, sorted))?;
            let fingerprint = digest((&setup, files, &machine.version))?;
            (setup, fingerprint)
        };
        let params = serde_json::to_string(
            &item.params.into_iter().map(|(k, v)| (k, v.into())).collect::<serde_json::Map<_, _>>(),
        )?;
        let stage = batch.folder.path().join("other").join(batch.runs.len().to_string());
        fs::create_dir(&stage)?;
        for (name, _) in &script.classes {
            let path = stage.join(name);
            let compiler = compiler.as_ref().ok_or("Missing COMSOL compiler.")?;
            fs::copy(compiler.folder.path().join(index.to_string()).join(name), &path)?;
            File::options().write(true).open(path)?.sync_all()?;
        }
        batch.runs.push(Run {
            script: index,
            params,
            setup,
            fingerprint,
            previous: item.previous,
            keep: item.keep,
            experiment,
            target: item.target,
        });
    }
    if !python_scripts.is_empty() {
        transfer::names(batch.originals.values().map(|file| file.name.as_str()))?;
    }
    for script in &batch.scripts {
        for name in &script.settings.outputs {
            if batch.originals.contains_key(&name.to_lowercase()) {
                return Err(format!("{name} is both an input and a result.").into());
            }
        }
    }
    Ok(batch)
}
