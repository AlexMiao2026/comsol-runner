//! Inspect declarations without running user code.

use crate::shared::Result;
use comsolq_engine::runs::{logs::Model, outputs, transfer, worker};
use comsolq_shared::{
    State,
    python::{PythonJob, package_key},
    queue::Param,
};
use std::collections::HashSet;

#[derive(Default)]
pub struct Settings {
    pub kind: String,
    pub python: Option<PythonJob>,
    pub inputs: Vec<String>,
    pub outputs: Vec<String>,
    pub study: Option<String>,
    pub gpu: bool,
    pub java_io: bool,
    pub minimum: Option<u32>,
    pub removes: bool,
    names: HashSet<String>,
}

impl Settings {
    fn directive(&mut self, line: &str) -> Result<()> {
        let words: Vec<_> = line.split_whitespace().collect();
        match words.as_slice() {
            ["//RUN", "kind", kind @ ("sweep" | "load" | "eigen" | "images")] if self.kind.is_empty() => {
                self.kind = kind.to_string()
            }
            ["//RUN", "in", files @ ..] if !files.is_empty() => {
                self.inputs.extend(files.iter().map(|f| f.replace('\\', "/")))
            }
            ["//RUN", "out", files @ ..] if !files.is_empty() => {
                self.outputs.extend(files.iter().map(|f| f.to_string()))
            }
            ["//RUN", "gpu", "ok"] => self.gpu = true,
            ["//RUN", "java-io"] => self.java_io = true,
            ["//RUN", "memory", gb] if self.minimum.is_none() => {
                self.minimum = Some(
                    gb.parse::<u32>()
                        .ok()
                        .filter(|n| *n > 0)
                        .and_then(|n| n.checked_mul(1024))
                        .ok_or("Give a positive whole number of GB after //RUN memory.")?,
                );
            }
            ["//RUN", ..] => return Err(format!("Check the script line {line}.").into()),
            _ => {}
        }
        Ok(())
    }

    pub fn validate(&self, params: &[Param], keep: bool) -> Result<()> {
        if self.python.is_some() {
            if keep {
                return Err("Python jobs have no model to keep.".into());
            }
            return Ok(());
        }
        if self.kind.is_empty() {
            return Err("Add //RUN kind sweep, eigen, load or images.".into());
        }
        if self.outputs.is_empty() {
            return Err("List the result files after //RUN out.".into());
        }
        if keep && (self.removes || self.kind == "images") {
            return Err("There is no model left to keep. Check ModelUtil.remove and --keep-model.".into());
        }
        for (key, _) in params {
            if !self.names.contains(key) {
                return Err(format!("There is no parameter named {key}.").into());
            }
        }
        let mut seen = HashSet::new();
        for file in &self.outputs {
            outputs::pattern(file)?;
            if !seen.insert(file.to_lowercase()) {
                return Err(format!("Two results have the name {file}.").into());
            }
            file_name(file)?;
        }
        Ok(())
    }
}

pub fn file_name(file: &str) -> Result<()> {
    if file.is_empty()
        || file.ends_with(['.', ' '])
        || file.contains(['/', '\\', ':'])
        || file.chars().any(char::is_control)
        || worker::reserved(file)
        || file.to_ascii_lowercase().ends_with(".class")
    {
        return Err(format!("Choose another file name for {file}.").into());
    }
    Ok(())
}

/// Read only the comment header. A line inside a multi-line string is never an input grant.
pub fn python(source: &str, script: &str, options: &PythonJob) -> Result<Settings> {
    let mut job = options.clone();
    for line in source.trim_start_matches('\u{feff}').lines().map(str::trim) {
        if !line.is_empty() && !line.starts_with('#') {
            break;
        }
        let mut words = line.split_whitespace();
        if words.next() != Some("#RUN") {
            continue;
        }
        match words.next() {
            Some("in") if words.clone().next().is_some() => job.inputs.extend(words.map(String::from)),
            Some("out") if words.clone().next().is_some() => job.outputs.extend(words.map(String::from)),
            Some("requires") if words.clone().next().is_some() => {
                job.requires.extend(words.flat_map(|s| s.split(',')).map(String::from));
            }
            _ => return Err(format!("Check the Python header line {line}.").into()),
        }
    }
    job.validate()?;
    for name in &mut job.requires {
        *name = package_key(name);
    }
    // A rerun already includes the merged declarations. Order does not affect the work.
    for values in [&mut job.inputs, &mut job.outputs, &mut job.requires] {
        values.sort();
        values.dedup();
    }
    if job.outputs.is_empty() {
        return Err("List Python results with --output or #RUN out.".into());
    }
    file_name(script)?;
    if script.starts_with('-') {
        return Err("Choose a Python script name that does not start with '-'.".into());
    }
    for input in &job.inputs {
        file_name(input)?;
    }
    for output in &job.outputs {
        file_name(output)?;
        outputs::pattern(output)?;
    }
    // Use the same portable paths and alias checks as the helper transfer.
    transfer::names(
        std::iter::once(script)
            .chain(job.inputs.iter().map(String::as_str))
            .chain(job.outputs.iter().filter(|name| !name.contains(['*', '?', '['])).map(String::as_str)),
    )?;
    Ok(Settings {
        kind: "sweep".into(),
        inputs: job.inputs.clone(),
        outputs: job.outputs.clone(),
        python: Some(job),
        ..Settings::default()
    })
}

pub fn target(settings: &Settings, machine: Option<&str>, state: &State) -> Result<()> {
    let Some(job) = &settings.python else { return Ok(()) };
    let hosts = &state.python_environments;
    if let Some(id) = machine {
        let environments = hosts.get(id).map(Vec::as_slice).unwrap_or_default();
        job.check_on(environments).map_err(|error| format!("{id}: {error}"))?;
    } else if !hosts.is_empty() {
        let mut failures = Vec::new();
        for (id, environments) in hosts {
            match job.check_on(environments) {
                Ok(()) => return Ok(()),
                Err(error) => failures.push(format!("{id}: {error}")),
            }
        }
        return Err(failures.join("\n").into());
    }
    Ok(())
}

pub fn model(model: &Model, study: Option<&str>) -> Result<Settings> {
    let selected = match study {
        Some(tag) => {
            model.studies.iter().find(|s| s.tag == tag).ok_or_else(|| format!("The model has no study {tag}."))?
        }
        None if model.studies.len() == 1 => &model.studies[0],
        None => {
            let tags = model.studies.iter().map(|s| s.tag.as_str()).collect::<Vec<_>>().join(", ");
            return Err(format!("Choose one study with --study. The model has {tags}.").into());
        }
    };
    if selected.tag == "look" || selected.tag.starts_with('-') {
        return Err(format!("Choose another study tag for {}.", selected.tag).into());
    }
    Ok(Settings {
        kind: selected.kind.clone(),
        outputs: model.files.clone(),
        study: Some(selected.tag.clone()),
        gpu: model.gpu,
        names: model.params.iter().map(|(k, _)| k.clone()).collect(),
        ..Settings::default()
    })
}

fn tokens<'a>(source: &'a str, mut script: Option<&mut Settings>) -> Result<Vec<&'a str>> {
    let mut code = Vec::new();
    let mut chars = source.char_indices().peekable();
    while let Some((start, first)) = chars.next() {
        if first.is_whitespace() {
            continue;
        }
        if first == '/' && chars.next_if(|(_, ch)| *ch == '/').is_some() {
            let end = chars.find(|(_, ch)| *ch == '\n').map_or(source.len(), |(offset, _)| offset);
            if let Some(settings) = script.as_deref_mut() {
                settings.directive(source[start..end].trim_end())?;
            }
            continue;
        }
        if first == '/' && chars.next_if(|(_, ch)| *ch == '*').is_some() {
            loop {
                let (_, ch) = chars.next().ok_or("A Java comment is missing */.")?;
                if ch == '*' && chars.next_if(|(_, ch)| *ch == '/').is_some() {
                    break;
                }
            }
            continue;
        }
        if matches!(first, '"' | '\'') {
            loop {
                let (_, ch) = chars.next().ok_or("A Java string is missing its closing quote.")?;
                if ch == first {
                    break;
                }
                if ch == '\\' {
                    chars.next();
                }
            }
        } else {
            let identifier = |ch: char| ch.is_alphanumeric() || matches!(ch, '_' | '$');
            if identifier(first) {
                while chars.next_if(|(_, ch)| identifier(*ch)).is_some() {}
            }
        }
        let end = chars.peek().map_or(source.len(), |(offset, _)| *offset);
        code.push(&source[start..end]);
    }
    Ok(code)
}

fn contains(code: &[&str], pattern: &[&str]) -> bool {
    code.windows(pattern.len()).any(|words| words == pattern)
}

fn restrictions(code: &[&str], settings: &mut Settings) -> Result<()> {
    if contains(code, &["System", ".", "getenv"]) || contains(code, &["System", ".", "getProperty"]) {
        return Err("COMSOL refuses System.getenv and System.getProperty. Use parameters instead.".into());
    }
    if !settings.java_io && (contains(code, &["java", ".", "io"]) || contains(code, &["java", ".", "nio"])) {
        return Err("Add //RUN java-io to use java.io or java.nio.".into());
    }
    settings.removes |= contains(code, &["ModelUtil", ".", "remove"]);
    Ok(())
}

pub fn helper(source: &str, settings: &mut Settings) -> Result<()> {
    restrictions(&tokens(source, None)?, settings)
}

pub fn script(source: &str, class: &str) -> Result<Settings> {
    if class.eq_ignore_ascii_case("RunModel") {
        return Err("RunModel is reserved for model files. Rename this script and its class.".into());
    }
    let mut settings = Settings::default();
    let code = tokens(source, Some(&mut settings))?;
    restrictions(&code, &mut settings)?;
    if !contains(&code, &["class", class])
        || !code.windows(10).any(|w| {
            w[..5] == ["public", "static", "void", "main", "("]
                && w[5] == "String"
                && (w[6..8] == ["[", "]"] || w[7..9] == ["[", "]"])
                && w[9] == ")"
        })
    {
        return Err(format!("Class {class} needs public static void main(String[] args).").into());
    }
    let mut config = false;
    let mut done = false;
    for (index, word) in code.iter().enumerate() {
        if let Some(value) = word.strip_prefix('"').and_then(|s| s.strip_suffix('"')) {
            if index >= 2 && matches!(code[index - 2], "println" | "print" | "printf") && code[index - 1] == "(" {
                config |= value.starts_with("[config]");
                done |= value.starts_with("ALL DONE");
            }
            settings.names.insert(value.split_once('=').map_or(value, |(key, _)| key).to_owned());
        }
    }
    if !config || !done {
        return Err("The script must print [config] before solving and ALL DONE at the end.".into());
    }
    Ok(settings)
}
