//! Only the executing computer can resolve the named environment.
use super::{
    Spec,
    command::Invocation,
    logs::{PYTHON_GROUP_ERROR, PYTHON_MEMORY_ERROR, Progress},
};
use comsolq_shared::python::PythonJob;
use std::ffi::OsString;
use std::io;

const BOOTSTRAP: &str = include_str!("bootstrap.py");
const UNKNOWN_EXIT: &str = "Cannot confirm the Python exit code. See script.log.";
const EXIT_PREFIX: &str = "Python exited with code ";
const EXIT_SUFFIX: &str = ". See script.log.";

pub(super) fn invocation(spec: &Spec, job: &PythonJob) -> io::Result<Invocation> {
    if spec.cores == 0 {
        return Err(io::Error::other("Python needs at least one core."));
    }
    let (program, environment) = crate::runs::python::resolve(job)?;
    let args = arguments(spec, &environment.name, &job.requires)?;
    Ok(Invocation { program, args, folder: spec.work.clone() })
}

fn arguments(spec: &Spec, environment: &str, requires: &[String]) -> io::Result<Vec<OsString>> {
    let mut params = serde_json::Map::new();
    for (name, value) in &spec.params {
        if params.insert(name.clone(), value.as_str().into()).is_some() {
            return Err(io::Error::other(format!("Duplicate Python parameter {name}.")));
        }
    }
    // Keep all job data out of the bootstrap source, including the script name.
    Ok(vec![
        "-I".into(),
        "-B".into(),
        "-S".into(),
        "-u".into(),
        "-X".into(),
        "utf8".into(),
        "-c".into(),
        BOOTSTRAP.into(),
        spec.cores.to_string().into(),
        serde_json::to_string(&params)?.into(),
        environment.into(),
        serde_json::to_string(requires)?.into(),
        spec.script.as_str().into(),
    ])
}

pub(super) fn failure(progress: &Progress, exit: Option<u32>, recovered: bool) -> Option<String> {
    match exit {
        _ if progress.error.as_deref() == Some(PYTHON_GROUP_ERROR) => progress.error.clone(),
        Some(0) => None,
        // A detached process can finish while the engine is down. Its exit code may be lost.
        None if recovered && progress.all_done => None,
        _ if progress.error.is_some() => progress.error.clone(),
        Some(code) => Some(format!("{EXIT_PREFIX}{code}{EXIT_SUFFIX}")),
        None => Some(UNKNOWN_EXIT.into()),
    }
}

/// Only worker messages may enter the inbox. Never forward text printed by the script.
pub fn diagnostic(error: &str) -> Option<&str> {
    if matches!(error, UNKNOWN_EXIT | PYTHON_MEMORY_ERROR | PYTHON_GROUP_ERROR) {
        return Some(error);
    }
    let code = error.strip_prefix(EXIT_PREFIX)?.strip_suffix(EXIT_SUFFIX)?.parse::<u32>().ok()?;
    (code != 0 && error == format!("{EXIT_PREFIX}{code}{EXIT_SUFFIX}")).then_some(error)
}

#[cfg(test)]
mod tests;
