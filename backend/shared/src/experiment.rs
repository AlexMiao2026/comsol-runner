//! Experiment numbers group comparable work. Only a job ID selects a particular run.
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;

pub fn code(raw: &str) -> Result<String, String> {
    if raw.is_empty() || !raw.bytes().all(|b| b.is_ascii_alphabetic()) {
        return Err("Use only letters A to Z for the project code.".into());
    }
    Ok(raw.to_ascii_uppercase())
}

pub fn machine_code(raw: &str) -> Result<String, String> {
    if !raw.as_bytes().first().is_some_and(u8::is_ascii_alphabetic) || !raw.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return Err("Start the computer code with a letter and use only letters A to Z and digits.".into());
    }
    Ok(raw.to_ascii_uppercase())
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExperimentSpec {
    pub code: String,
    pub name: String,
    /// Zero requests a new round from the queue.
    pub round: u32,
    pub task: Option<u32>,
    pub parameter_set: Option<u32>,
    pub task_key: Option<String>,
    pub parameter_key: Option<String>,
    #[serde(default)]
    pub machines: Vec<String>,
}

impl ExperimentSpec {
    pub fn parse(id: &str) -> Result<Self, String> {
        let Some(Selector { project, round: Some(round), task: Some(task), set: Some(set), machine: None }) =
            selector(id)
        else {
            return Err("Give the project code, round, task and parameter set, such as FN8.1.2.".into());
        };
        Ok(Self {
            code: project.to_ascii_uppercase(),
            round,
            task: Some(task),
            parameter_set: Some(set),
            ..Self::default()
        })
    }

    pub fn validate(&self) -> Result<(), String> {
        code(&self.code)?;
        if self.task == Some(0) || self.parameter_set == Some(0) {
            return Err("Task and parameter set numbers start at 1.".into());
        }
        validate_keys(&self.task_key, &self.parameter_key)
    }
}

fn validate_keys(task: &Option<String>, parameter: &Option<String>) -> Result<(), String> {
    for key in task.iter().chain(parameter) {
        if key.is_empty() || key.trim() != key || key.chars().any(char::is_control) {
            return Err("Give a task or parameter key without blank ends or control characters.".into());
        }
    }
    Ok(())
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Experiment {
    pub project_code: String,
    pub round: u32,
    pub task: u32,
    pub parameter_set: u32,
    pub machine_code: Option<String>,
    pub task_key: Option<String>,
    pub parameter_key: Option<String>,
    pub id: String,
    pub display_id: String,
}

impl Ord for Experiment {
    fn cmp(&self, other: &Self) -> Ordering {
        let fields = |e: &Self| (e.round, e.task, e.parameter_set);
        self.project_code
            .cmp(&other.project_code)
            .then_with(|| fields(self).cmp(&fields(other)))
            .then_with(|| compare_display(&self.display_id, &other.display_id))
            .then_with(|| self.machine_code.cmp(&other.machine_code))
            .then_with(|| self.id.cmp(&other.id))
            .then_with(|| self.task_key.cmp(&other.task_key))
            .then_with(|| self.parameter_key.cmp(&other.parameter_key))
    }
}

impl PartialOrd for Experiment {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// Compare complete labels by numeric runs, including computer codes such as W2 and W10.
pub fn compare_display(mut left: &str, mut right: &str) -> Ordering {
    while let (Some(a), Some(b)) = (left.as_bytes().first(), right.as_bytes().first()) {
        if a.is_ascii_digit() && b.is_ascii_digit() {
            let (x, rest_left) = left.split_at(left.bytes().take_while(u8::is_ascii_digit).count());
            let (y, rest_right) = right.split_at(right.bytes().take_while(u8::is_ascii_digit).count());
            let digits_x = x.trim_start_matches('0');
            let digits_y = y.trim_start_matches('0');
            let order = (digits_x.len(), digits_x, x.len()).cmp(&(digits_y.len(), digits_y, y.len()));
            if order != Ordering::Equal {
                return order;
            }
            left = rest_left;
            right = rest_right;
        } else if a == b && a.is_ascii() {
            left = &left[1..];
            right = &right[1..];
        } else {
            return left.cmp(right);
        }
    }
    left.len().cmp(&right.len())
}

impl Experiment {
    pub fn new(
        project_code: String,
        round: u32,
        task: u32,
        parameter_set: u32,
        task_key: Option<String>,
        parameter_key: Option<String>,
        machine_code: Option<String>,
    ) -> Self {
        let id = format!("{project_code}{round}.{task}.{parameter_set}");
        Self { project_code, round, task, parameter_set, task_key, parameter_key, id, ..Self::default() }
            .with_machine(machine_code)
    }

    pub fn with_machine(mut self, machine_code: Option<String>) -> Self {
        self.display_id = machine_code.as_ref().map_or_else(|| self.id.clone(), |code| format!("{}-{code}", self.id));
        self.machine_code = machine_code;
        self
    }

    /// Check copied history before trusting either the label or its component fields.
    pub fn validate(&self) -> Result<(), String> {
        validate_keys(&self.task_key, &self.parameter_key)?;
        let canonical = Self::new(
            code(&self.project_code)?,
            self.round,
            self.task,
            self.parameter_set,
            self.task_key.clone(),
            self.parameter_key.clone(),
            self.machine_code.as_deref().map(machine_code).transpose()?,
        );
        if self.round == 0 || self.task == 0 || self.parameter_set == 0 || *self != canonical {
            return Err("The experiment number does not match its fields.".into());
        }
        Ok(())
    }

    pub fn matches(&self, query: &str) -> bool {
        matches_display(&self.display_id, query)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Selector<'a> {
    pub project: &'a str,
    pub round: Option<u32>,
    pub task: Option<u32>,
    pub set: Option<u32>,
    pub machine: Option<&'a str>,
}

fn number(field: &str) -> Option<u32> {
    if field.starts_with('0') || !field.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    field.parse().ok()
}

pub fn selector(query: &str) -> Option<Selector<'_>> {
    let len = query.bytes().take_while(u8::is_ascii_alphabetic).count();
    if len == 0 {
        return None;
    }
    let (project, tail) = query.split_at(len);
    let mut parsed = Selector { project, round: None, task: None, set: None, machine: None };
    if tail.is_empty() {
        return Some(parsed);
    }
    let mut fields = tail.split('.');
    parsed.round = Some(number(fields.next()?)?);
    if let Some(task) = fields.next() {
        parsed.task = Some(number(task)?);
    }
    if let Some(set) = fields.next() {
        let value = if let Some((value, machine)) = set.split_once('-') {
            machine_code(machine).ok()?;
            parsed.machine = Some(machine);
            value
        } else {
            set
        };
        parsed.set = Some(number(value)?);
    }
    fields.next().is_none().then_some(parsed)
}

pub fn valid_selector(query: &str) -> bool {
    selector(query).is_some()
}

pub fn matches_display(display_id: &str, query: &str) -> bool {
    if let Some(machine) = query.strip_prefix('-') {
        return display_id.rsplit_once('-').is_some_and(|(_, suffix)| suffix.eq_ignore_ascii_case(machine));
    }
    let Some(parsed) = selector(query) else { return false };
    let Some(prefix) = display_id.get(..query.len()) else { return false };
    if !prefix.eq_ignore_ascii_case(query) {
        return false;
    }
    match display_id.as_bytes().get(query.len()) {
        None => true,
        Some(next) if parsed.round.is_none() => next.is_ascii_digit(),
        Some(b'.') => parsed.set.is_none(),
        Some(b'-') => parsed.set.is_some() && parsed.machine.is_none(),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn submission_needs_all_numbers_and_no_machine() {
        let spec = ExperimentSpec::parse("fan8.2.11").unwrap();
        assert_eq!((&*spec.code, spec.round, spec.task, spec.parameter_set), ("FAN", 8, Some(2), Some(11)));
        for bad in ["", "F", "F1", "F1.2", "F1.2.3-M", "F01.2.3", "F1.2.0", "F1.+2.3", "F1.2.3.4", "1.2.3"] {
            assert!(ExperimentSpec::parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn copied_numbers_must_agree_with_their_fields() {
        let mut run = Experiment::new("F".into(), 1, 2, 3, None, None, Some("W2".into()));
        assert!(run.validate().is_ok());
        run.machine_code = Some("M".into());
        assert!(run.validate().is_err());
        run = run.with_machine(None);
        assert_eq!(run.display_id, "F1.2.3");
        assert!(run.validate().is_ok());
        run.round = 2;
        assert!(run.validate().is_err());
    }

    #[test]
    fn queries_match_whole_fields_including_the_machine() {
        let run = Experiment::new("FAN".into(), 10, 22, 31, None, None, Some("W2".into()));
        for query in ["fan", "Fan10", "FAN10.22", "FAN10.22.31", "fan10.22.31-w2", "-w2"] {
            assert!(run.matches(query), "{query}");
        }
        for query in ["FA", "FAN1", "FAN10.2", "FAN10.22.3", "FAN10.22.31-W", "FAN10.22.31-", "FAN10.22.31-M", "-W"] {
            assert!(!run.matches(query), "{query}");
        }
        assert!(Experiment::new("FAN".into(), 9, 22, 31, None, None, None) < run);
        assert!(Experiment::new("FAN".into(), 10, 3, 31, None, None, None) < run);
        assert!(Experiment::new("FAN".into(), 10, 22, 4, None, None, None) < run);
        assert!(run < run.clone().with_machine(Some("W10".into())));
        assert_eq!(compare_display("FAN9.1.1-M", "FAN10.1.1-M"), Ordering::Less);
    }
}
