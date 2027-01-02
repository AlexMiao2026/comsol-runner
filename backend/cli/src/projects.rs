use crate::shared::{Args, Failure, Runner};
use comsolq_pages::projects::{Memory, ProjectsIntent};
use comsolq_pages::queue;

pub fn projects(runner: &Runner, mut args: Args) -> Result<String, Failure> {
    let name = args.word();
    args.done()?;
    let state = runner.state()?;
    let mut page = Memory::default();
    if let Some(name) = name.as_ref() {
        page.act(ProjectsIntent::Pick { name: name.clone() });
    }
    let (rows, more, _) = queue::Memory::default().inspect(&state);
    let view = page.view(&state, rows, more);
    if let Some(name) = name {
        let Some(item) = view.selected.filter(|p| p.name == name) else {
            return Err(Failure::refused(format!("No project named {name}.")));
        };
        if runner.json {
            return Ok(serde_json::json!(item).to_string());
        }
        let mut lines = vec![format!("{}  {}  {}", item.name, item.about, item.storage.total)];
        lines.push(item.counts.iter().map(|c| format!("{} {}", c.label, c.value)).collect::<Vec<_>>().join("  "));
        for run in item.runs {
            let id = crate::experiments::label(&run.badge, &run.id);
            lines.push(format!("{id}  {}  {}  {}", run.name, run.status, run.elapsed));
        }
        return Ok(lines.join("\n"));
    }
    if runner.json {
        return Ok(serde_json::json!(view.choices).to_string());
    }
    Ok(view
        .choices
        .iter()
        .map(|p| format!("{}  {}  {}", p.name, p.summary, p.issue).trim_end().to_owned())
        .collect::<Vec<_>>()
        .join("\n"))
}
