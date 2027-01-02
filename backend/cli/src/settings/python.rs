use crate::shared::{Args, Failure, Output, Runner, table};
use comsolq_shared::State;

pub fn python(runner: &Runner, args: Args) -> Result<Output, Failure> {
    args.done()?;
    environments(&runner.state()?, runner.json)
}

fn environments(state: &State, json: bool) -> Result<Output, Failure> {
    if state.python_version != 1 {
        return Err(Failure::refused("This engine does not support Python jobs."));
    }
    if json {
        return Ok(Output::success(
            serde_json::json!({
                "pythonVersion": state.python_version, "pythonEnvironments": state.python_environments,
            })
            .to_string(),
        ));
    }
    let mut rows = Vec::new();
    for (machine, environments) in &state.python_environments {
        for environment in environments {
            let details = environment.error.clone().unwrap_or_else(|| {
                environment
                    .packages
                    .iter()
                    .map(|(name, version)| format!("{name} {version}"))
                    .collect::<Vec<_>>()
                    .join(", ")
            });
            rows.push(vec![
                machine.clone(),
                environment.name.clone(),
                environment.version.clone(),
                environment.platform.clone(),
                details,
            ]);
        }
    }
    Ok(Output::success(if rows.is_empty() { "No Python environments reported.".into() } else { table(&rows, &[]) }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    #[test]
    fn reports_registered_packages_and_probe_errors_by_machine() {
        let mut state = State::default();
        assert!(environments(&state, true).is_err());
        state.python_version = 1;
        let report = |state: &State| serde_json::from_str::<Value>(&environments(state, true).unwrap().text).unwrap();
        assert_eq!(report(&state), json!({"pythonVersion": 1, "pythonEnvironments": {}}));
        state.python_environments = serde_json::from_value(json!({
            "win": [{"name":"default", "version":"3.13", "platform":"win32", "packages":{"numpy":"2.2"}, "error":null}],
            "mac": [{"name":"other", "version":"", "platform":"", "packages":{}, "error":"Interpreter missing."}]
        }))
        .unwrap();
        let result = report(&state);
        assert_eq!(result["pythonEnvironments"]["win"][0]["packages"]["numpy"], "2.2");
        assert_eq!(result["pythonEnvironments"]["mac"][0]["error"], "Interpreter missing.");
        let text = environments(&state, false).unwrap().text;
        assert!(text.contains("numpy 2.2") && text.contains("Interpreter missing."));
    }
}
