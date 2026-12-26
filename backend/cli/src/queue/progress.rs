//! Progress queries use the queue's read-only report. Watches already have a live state.
use crate::shared::{Args, Failure, Output, Runner, job};
use comsolq_shared::queue::progress::{Progress, Scope as Selection, has_project, saved, summary};
use comsolq_shared::queue::{Job, Request, RunCounts};
use comsolq_shared::{Answer, State};

fn query(mut args: Args) -> Result<Request, Failure> {
    let eta = args.flag("--eta");
    let all = args.flag("--all-projects");
    let project = args.value("--project")?;
    let batch = args.value("--batch")?;
    args.done()?;
    let scope = match (project, batch, all) {
        (None, None, false) => Selection::All,
        (Some(name), None, false) => Selection::Project(name),
        (None, None, true) => Selection::AllProjects,
        (None, Some(id), false) => {
            if id.contains('.') {
                return Err(Failure::refused("Use a submission number such as J142 for --batch."));
            }
            Selection::Batch(job(id)?)
        }
        _ => return Err(Failure::refused("Choose only one of --project, --batch or --all-projects.")),
    };
    Ok(Request::Progress { scope, eta })
}

pub fn progress(runner: &Runner, args: Args) -> Result<Output, Failure> {
    let Answer::Report(report) = runner.ask(query(args)?)? else {
        return Err(Failure::refused("The engine did not give a progress report."));
    };
    Ok(Output { text: if runner.json { report.data.to_string() } else { report.message }, code: report.code })
}

pub(super) struct Scope(pub(super) Option<String>);

impl Scope {
    pub fn parse(mut args: Args) -> Result<Self, Failure> {
        let project = args.value("--project")?;
        args.done()?;
        Ok(Self(project))
    }

    pub fn check(&self, state: &State) -> Result<(), Failure> {
        if let Some(name) = &self.0
            && !has_project(state, name)
        {
            return Err(Failure::refused(format!("No project named {name}.")));
        }
        Ok(())
    }

    pub fn includes(&self, job: &Job) -> bool {
        self.0.as_ref().is_none_or(|name| job.project == *name)
    }

    pub fn saved(&self, state: &State) -> Option<RunCounts> {
        saved(state, self.0.as_deref())
    }

    pub fn progress(&self, state: &State) -> Progress<'_> {
        summary(state, self.0.as_deref(), None)
    }
}

#[test]
fn progress_rejects_ambiguous_scopes_and_run_numbers() {
    let parse = |s: &str| query(Args::new(s.split_whitespace().map(String::from).collect()));
    for bad in [
        "--batch",
        "--batch X",
        "--batch J2.1",
        "--batch J2 --project fan-noise",
        "--project fan-noise --all-projects",
        "--all-projects --batch J2",
        "--eta --eta",
    ] {
        assert!(parse(bad).is_err(), "{bad}");
    }
    assert_eq!(
        parse("--batch J2 --eta").unwrap(),
        Request::Progress { scope: Selection::Batch("J2".into()), eta: true }
    );
}
