mod build;
mod maintenance;
mod project;

use builder_core::{
    normalize_standard_command, parse_common_args, parse_tier_selection, project_root_from_environment,
    standard_project_command, BuildError, BuildResult, CleanLevel, Runtime,
};
use std::process::ExitCode;

const ID: &str = "comsolrunner";

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("COMSOL runner Builder failed: {error}");
            ExitCode::FAILURE
        }
    }
}

fn needs_lock(action: &str) -> bool {
    matches!(action, "dev" | "build" | "app-self" | "run" | "test" | "kill" | "unlock" | "clean")
}

fn run() -> BuildResult<()> {
    let args = parse_common_args()?;
    let rt = Runtime::new(project_root_from_environment(ID)?, &args)?;
    let command = if args.command.is_empty() {
        standard_project_command(&rt, "COMSOL runner Builder")?
    } else {
        normalize_standard_command(&args.command)
    };
    let _lock = if command.first().is_some_and(|action| needs_lock(action)) {
        Some(rt.acquire_operation_lock()?)
    } else {
        None
    };
    match command.as_slice() {
        [op] if op == "quit" => Ok(()),
        [op] if op == "info" || op == "help" => maintenance::info(&rt),
        [op] if op == "doctor" => maintenance::doctor(&rt),
        [op] if op == "test" => rt.total(|| maintenance::test(&rt, false)),
        [op, scope] if op == "test" && scope == "full" => rt.total(|| maintenance::test(&rt, true)),
        [op] if op == "dev" => rt.total(|| build::dev(&rt)),
        [op, target, args @ ..] if op == "build" && target == "installer" => rt.total(|| build::installer(&rt, args)),
        [op, selection] if op == "build" => rt.total(|| {
            for tier in parse_tier_selection(selection)? {
                rt.phase(tier.output_label(), || build::tier(&rt, tier))?;
            }
            Ok(())
        }),
        [op, args @ ..] if op == "app-self" => rt.total(|| build::app_self(&rt, args)),
        [op, tier] if op == "run" => project::run_tier(&rt, tier),
        [op] if op == "reveal" => {
            let root = project::output_root(&rt)?;
            rt.require_directory(&root, "Builder output")?;
            rt.reveal(&root)
        }
        [op] if op == "kill" || op == "unlock" => project::stop(&rt),
        [op] if op == "clean" => maintenance::clean(&rt, CleanLevel::Build),
        [op, level] if op == "clean" => maintenance::clean(&rt, CleanLevel::parse(level)?),
        _ => Err(BuildError::new(format!("Unknown command for {}. Use info to list commands.", rt.host().label()))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mutating_commands_take_the_operation_lock_after_normalization() {
        for key in ["d", "123", "4", "A", "v", "S", "test", "k", "u", "C"] {
            assert!(needs_lock(&normalize_standard_command(&[key.into()])[0]));
        }
        for key in ["Q", "O", "I", "B", "help"] {
            assert!(!needs_lock(&normalize_standard_command(&[key.into()])[0]));
        }
    }
}
