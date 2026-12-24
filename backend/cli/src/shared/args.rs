//! The words behind `comsolq`. Every command takes out what it knows, and nothing may be left over.

use super::Failure;
use std::path;
use std::str::FromStr;

// Leave gaps when taking options out. In `--note --kill J1`, removing --kill must not make J1 the note.
pub struct Args(Vec<Option<String>>);

impl Args {
    pub fn new(words: Vec<String>) -> Self {
        Self(words.into_iter().map(Some).collect())
    }

    /// Whether this option was given.
    pub fn flag(&mut self, name: &str) -> bool {
        let Some(at) = self.find(name) else { return false };
        self.0[at] = None;
        true
    }

    fn find(&self, name: &str) -> Option<usize> {
        self.0.iter().position(|word| word.as_deref() == Some(name))
    }

    /// A flag with an optional on/off behind it.
    pub fn switch(&mut self, name: &str) -> Option<bool> {
        let at = self.find(name)?;
        self.0[at] = None;
        match self.0.get(at + 1).and_then(Option::as_deref) {
            Some("on" | "off") => Some(self.0[at + 1].take().as_deref() == Some("on")),
            _ => Some(true),
        }
    }

    /// What stands behind this option.
    pub fn value(&mut self, name: &str) -> Result<Option<String>, Failure> {
        let Some(at) = self.find(name) else { return Ok(None) };
        self.0[at] = None;
        let value = self.0.get_mut(at + 1).and_then(Option::take);
        if value.as_ref().is_none_or(|word| word.trim().is_empty() || word.starts_with("--")) {
            return Err(Failure::refused(format!("{name} needs a value behind it.")));
        }
        Ok(value)
    }

    pub fn required(&mut self, name: &str) -> Result<String, Failure> {
        self.value(name)?.ok_or_else(|| Failure::refused(format!("Give {name} and its value.")))
    }

    pub fn seconds(&mut self, name: &str) -> Result<Option<u64>, Failure> {
        let Some(value) = self.value(name)? else { return Ok(None) };
        let invalid = || Failure::refused(format!("{name} needs a time such as 10s, 25m, 4h or 1d."));
        let (number, unit) = value.split_at_checked(value.len() - 1).ok_or_else(invalid)?;
        let scale = match unit {
            "s" => 1,
            "m" => 60,
            "h" => 3600,
            "d" => 86400,
            _ => return Err(invalid()),
        };
        let seconds = number.parse::<u64>().ok().and_then(|n| n.checked_mul(scale)).ok_or_else(invalid)?;
        if seconds == 0 && name != "--for" {
            return Err(invalid());
        }
        Ok(Some(seconds))
    }

    /// The same as a number.
    pub fn number<T: FromStr>(&mut self, name: &str) -> Result<Option<T>, Failure> {
        let parse = |text: String| {
            text.parse().map_err(|_| Failure::refused(format!("{name} needs a whole number, not \"{text}\".")))
        };
        self.value(name)?.map(parse).transpose()
    }

    /// The next word that is no option.
    pub fn word(&mut self) -> Option<String> {
        self.0.iter_mut().find(|slot| slot.as_ref().is_some_and(|word| !word.starts_with("--")))?.take()
    }

    /// With no command, the options belong to list.
    pub fn command(&mut self) -> Option<String> {
        let first = self.0.iter_mut().find(|word| word.is_some())?;
        if first.as_deref()?.starts_with("--") { None } else { first.take() }
    }

    pub fn jobs(mut self, required: bool) -> Result<Vec<String>, Failure> {
        let mut jobs = Vec::new();
        while let Some(word) = self.word() {
            jobs.push(job(word)?);
        }
        self.done()?;
        if required && jobs.is_empty() {
            return Err(Failure::refused("Name at least one job, for example J141 or J142.4."));
        }
        Ok(jobs)
    }

    pub fn project(&mut self) -> Result<(bool, Option<String>), Failure> {
        match (self.flag("--mine"), self.value("--project")?) {
            (true, Some(_)) => Err(Failure::refused("Choose --mine or --project, not both.")),
            selection => Ok(selection),
        }
    }

    pub fn done(self) -> Result<(), Failure> {
        match self.0.into_iter().flatten().next() {
            None => Ok(()),
            Some(word) => Err(Failure::refused(format!(
                "\"{word}\" means nothing here. `comsolq help` names what can stand here."
            ))),
        }
    }
}

pub fn job(word: String) -> Result<String, Failure> {
    if comsolq_shared::queue::valid_id(&word) {
        return Ok(word);
    }
    Err(Failure::refused(format!("Expected a job like J141 or J142.4, got \"{word}\".")))
}

/// The engine can have a different working directory. The destination need not exist yet.
pub fn absolute(word: String) -> Result<String, Failure> {
    let path = path::absolute(&word).map_err(|why| Failure::refused(format!("Cannot locate {word}: {why}")))?;
    path.into_os_string().into_string().map_err(|_| Failure::refused("This path is not valid Unicode."))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(line: &str) -> Args {
        Args::new(line.split(' ').map(Into::into).collect())
    }

    #[test]
    fn options_can_stand_anywhere() {
        let mut args = args("machine --cores 20 win --pause");
        assert_eq!(args.number::<u32>("--cores").unwrap(), Some(20));
        assert!(args.flag("--pause") && !args.flag("--resume"));
        assert_eq!([args.word(), args.word(), args.word()], [Some("machine".into()), Some("win".into()), None]);
        args.done().unwrap();
    }

    #[test]
    fn a_mistake_is_named() {
        assert!(args("--cores").value("--cores").unwrap_err().text.contains("--cores needs a value"));
        assert!(args("--cores --memory 5").value("--cores").is_err());
        assert!(args("--cores many").number::<u32>("--cores").unwrap_err().text.contains("\"many\""));
        assert!(args("--coers 5").done().unwrap_err().text.contains("--coers"));
    }
}
