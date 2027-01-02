//! Jobs select a named environment. Only its computer knows the interpreter path.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

pub fn is_script(path: impl AsRef<Path>) -> bool {
    path.as_ref().extension().is_some_and(|ext| ext == "py")
}

pub fn runtime(path: impl AsRef<Path>) -> &'static str {
    if is_script(path) { "python" } else { "comsol" }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PythonJob {
    pub environment: String,
    pub requires: Vec<String>,
    pub inputs: Vec<String>,
    pub outputs: Vec<String>,
}

impl Default for PythonJob {
    fn default() -> Self {
        Self { environment: "default".into(), requires: vec![], inputs: vec![], outputs: vec![] }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PythonEnvironment {
    pub name: String,
    pub version: String,
    pub platform: String,
    /// Installed distributions by normalized name, with their reported versions.
    pub packages: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

fn valid_name(name: &str) -> bool {
    name.starts_with(|c: char| c.is_ascii_alphanumeric())
        && name.ends_with(|c: char| c.is_ascii_alphanumeric())
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
}

/// Python distribution names are case insensitive and treat each run of separators alike.
pub fn package_key(name: &str) -> String {
    let mut key = String::with_capacity(name.len());
    for c in name.chars() {
        if matches!(c, '.' | '-' | '_') {
            if !key.ends_with('-') {
                key.push('-');
            }
        } else {
            key.push(c.to_ascii_lowercase());
        }
    }
    key
}

impl PythonJob {
    pub fn validate_name(name: &str) -> Result<(), String> {
        if !valid_name(name) {
            return Err("Give a Python environment name with letters or digits and only . - _ between them.".into());
        }
        Ok(())
    }

    pub fn validate(&self) -> Result<(), String> {
        Self::validate_name(&self.environment)?;
        for name in &self.requires {
            if !valid_name(name) {
                return Err(format!("Give a Python package name without a version or path instead of {name:?}."));
            }
        }
        Ok(())
    }

    pub fn check_on(&self, environments: &[PythonEnvironment]) -> Result<(), String> {
        let environment = environments
            .iter()
            .find(|env| env.name == self.environment)
            .ok_or_else(|| format!("Python environment {} is not registered.", self.environment))?;
        self.check(environment)
    }

    pub fn check(&self, environment: &PythonEnvironment) -> Result<(), String> {
        self.validate()?;
        if self.environment != environment.name {
            return Err(format!("Expected Python environment {}, found {}.", self.environment, environment.name));
        }
        if let Some(error) = &environment.error {
            return Err(format!("Python environment {} is unavailable. {error}", self.environment));
        }
        for name in &self.requires {
            if !environment.packages.contains_key(&package_key(name)) {
                return Err(format!("Python environment {} is missing {name}.", self.environment));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::work::Submit;
    use serde_json::json;

    #[test]
    fn a_submission_round_trips_with_or_without_python() {
        let legacy = json!({
            "files": ["fan-noise.java"], "params": [], "each": [], "tell": "end", "again": false, "change": {}
        });
        let mut submit: Submit = serde_json::from_value(legacy).unwrap();
        let wire = serde_json::to_value(&submit).unwrap();
        assert!(wire.get("python").is_none());
        assert!(wire.get("requestId").is_none());
        assert_eq!(runtime(&submit.files[0]), "comsol");
        assert_eq!(submit.python_options().unwrap(), None);
        submit.files.push("fan-noise.py".into());
        assert!(submit.python_options().is_err());
        submit.files.remove(0);
        assert_eq!(submit.python_options().unwrap(), Some(PythonJob::default()));
        assert_eq!(runtime(&submit.files[0]), "python");
        submit.request_id = Some("batch-4".into());
        submit.python = Some(Box::new(PythonJob {
            requires: vec!["numpy".into()],
            inputs: vec!["curve.csv".into()],
            outputs: vec!["*.json".into()],
            ..Default::default()
        }));
        let wire = serde_json::to_value(&submit).unwrap();
        assert_eq!(wire["requestId"], "batch-4");
        assert_eq!(wire["python"]["environment"], "default");
        assert_eq!(serde_json::from_value::<Submit>(wire).unwrap(), submit);
        submit.study = Some("study1".into());
        assert!(submit.python_options().is_err());
        submit.study = None;
        submit.files = vec!["fan-noise.java".into()];
        assert!(submit.python_options().is_err());
        assert_eq!(serde_json::from_value::<PythonJob>(json!({})).unwrap(), PythonJob::default());
        assert!(serde_json::from_value::<PythonJob>(json!({"executable": "python"})).is_err());
    }

    #[test]
    fn a_job_needs_a_matching_healthy_environment_with_its_packages() {
        let job = PythonJob { requires: vec!["Scikit_.Learn".into()], ..Default::default() };
        let mut environment = PythonEnvironment {
            name: "default".into(),
            version: "3.13".into(),
            platform: "win32".into(),
            ..Default::default()
        };
        assert!(job.check_on(&[]).is_err());
        assert!(job.check(&environment).unwrap_err().contains("Scikit_.Learn"));
        environment.packages.insert("scikit-learn".into(), "1.7".into());
        job.check_on(std::slice::from_ref(&environment)).unwrap();
        environment.error = Some("Probe failed.".into());
        assert!(job.check(&environment).unwrap_err().contains("Probe failed."));
        environment.error = None;
        environment.name = "other".into();
        assert!(job.check(&environment).is_err());
    }

    #[test]
    fn names_cannot_select_executables_or_install_packages() {
        PythonJob::validate_name("science-3.13").unwrap();
        for name in ["", "../python", r"C:\python.exe", "--version", "numpy>=2", "scipy,foo"] {
            assert!(PythonJob::validate_name(name).is_err());
            assert!(PythonJob { requires: vec![name.into()], ..Default::default() }.validate().is_err());
        }
    }
}
