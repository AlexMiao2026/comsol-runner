use super::*;
use std::fs;
use std::io::Write;

#[test]
fn read_only_new_lines_and_recover_from_disk() -> io::Result<()> {
    let home = tempfile::tempdir()?;
    let folder = home.path();
    let mut logs = Logs::new("sweep");
    assert!(!logs.read(folder, false)?);
    let mut script = File::create(folder.join(SCRIPT_LOG))?;
    let mut batch = File::create(folder.join(BATCH_LOG))?;
    write!(script, "[config] {{length=60[mm], gpu=on}}\r\n[elements] 582\n[steps] ")?;
    write!(batch, "<---- Compile Equations: Frequency in Study 1\nParameter freq = 50\n")?;
    write!(batch, "<---- Stationary Solver 1 in Study 1\nParameter freq = 50\nParameter length = 60\n")?;
    assert!(logs.read(folder, false)?);
    assert!(logs.progress.started);
    assert_eq!(logs.progress.done, 0);
    assert_eq!(logs.progress.total, None);
    assert_eq!(logs.progress.percent(2.0, None), None);
    assert!(!logs.read(folder, false)?);
    assert_eq!(logs.progress.lines, 7);

    writeln!(script, "8")?;
    write!(batch, "Using cuDSS.\r\nParameter freq = 100\n")?;
    assert!(logs.read(folder, false)?);
    assert_eq!(logs.progress.elements, Some(582));
    assert!(logs.progress.used_cudss);
    assert_eq!(logs.progress.done, 1);
    assert_eq!(logs.progress.percent(4.0, None), Some(12));
    assert_eq!(logs.progress.percent(6.0, None), Some(18));
    assert_eq!(logs.progress.percent(10.0, None), Some(23));
    write!(script, "ALL DONE GPU")?;
    assert!(!logs.read(folder, false)?);
    assert!(logs.success(&[]).is_err());
    assert!(logs.read(folder, true)?);
    assert_eq!(logs.progress.percent(12.0, None), Some(99));
    assert!(logs.success(&[("length".into(), "60[mm]".into())]).is_ok());
    assert!(logs.success(&[("length".into(), "6".into())]).is_err());

    let mut recovered = Logs::new("sweep");
    assert!(recovered.read(folder, true)?);
    assert_eq!(recovered.progress.done, 8);
    assert_eq!(logs.progress.lines, recovered.progress.lines);
    assert!(recovered.success(&[]).is_ok());
    Ok(())
}

#[test]
fn gpu_memory_failures_are_read_from_either_stream() {
    for message in ["GPU out of memory", "CUDA_ERROR_OUT_OF_MEMORY", "CUDSS_STATUS_ALLOC_FAILED"] {
        let mut p = Progress::default();
        p.script(message);
        assert_eq!(p.error.take().as_deref(), Some(message));
        p.batch(message);
        assert_eq!(p.error.as_deref(), Some(message));
    }
}

#[test]
fn stationary_progress_belongs_only_to_the_current_solve() {
    let mut p = Logs::new("load").progress;
    p.script("[steps] 2");
    p.batch("---------- Current Progress: 100 % - Updating selections");
    assert_eq!(p.modeling.as_deref(), Some("Updating selections"));
    assert_eq!(p.percent(0.1, None), Some(0));
    p.batch("------ Current Progress: 60 % - Generating equations");
    assert_eq!(p.modeling.as_deref(), Some("Generating equations"));
    assert_eq!(p.percent(0.2, None), Some(0));
    p.batch("<---- Stationary Solver 1 in Study 1");
    assert_eq!(p.percent(1.0, None), Some(0));
    p.batch("---        Current Progress:  36 % - Matrix factorization");
    assert_eq!(p.percent(2.0, None), Some(18));
    p.batch("-------    Current Progress:  77 % - Matrix factorization");
    assert_eq!(p.percent(3.0, None), Some(38));
    p.batch("---------- Current Progress: 100 % - Solving linear system");
    assert_eq!(p.percent(4.0, None), Some(49));
    assert_eq!(p.done, 0);
    p.batch("Ended at 12:00:00.");
    p.batch("---------  Current Progress:  92 % - Evaluating");
    assert_eq!(p.percent(5.0, None), Some(50));
    p.batch("<---- Stationary Solver 1 in Study 1");
    p.batch("-          Current Progress:  18 % - Assembling residual");
    assert_eq!(p.percent(6.0, None), Some(59));
}

#[test]
fn load_steps_are_solves_and_never_go_back() {
    let mut p = Logs::new("load").progress;
    p.script("[steps] 2");
    p.batch("<---- Stationary Solver 1 in Study 1");
    p.batch("Continuation parameter load = 0.5");
    p.batch("Current Progress:  50 % - Matrix factorization");
    assert_eq!(p.percent(2.0, None), Some(25));
    p.batch("Continuation parameter load = 0.25");
    p.batch("Current Progress:  25 % - Solving");
    assert_eq!(p.percent(3.0, None), Some(25));
    assert_eq!(p.done, 0);
    assert!(p.first_solve_over);
    p.batch("Ended at 2026-12-22 18:00:00.");
    assert_eq!(p.percent(4.0, None), Some(50));
    p.batch("<---- Time-Dependent Solver 2 in Study 2");
    p.batch("Current Progress:  50 % - Solving");
    assert_eq!(p.percent(8.0, None), Some(75));
    p.script("[percent] 85");
    p.script("[percent] 10");
    assert_eq!(p.percent(9.0, None), Some(85));
}

#[test]
fn memory_and_iterations_belong_to_the_solver() {
    let mut p = Logs::new("eigen").progress;
    p.batch("<---- Eigenvalue Solver 1 in Study 1");
    p.batch("Number of degrees of freedom solved for: 12000.");
    assert_eq!(p.unknowns, Some(12000));
    p.batch("Number of degrees of freedom solved for: 42500 (plus 20 internal DOFs).");
    p.batch("Current Progress: 30 % - Matrix factorization");
    p.batch("Current Progress: 35 % - Matrix factorization");
    assert!(!p.first_solve_over);
    p.batch("Memory: 3021/3050 4430/4500");
    p.batch("Current Progress: 39 % - Solving");
    p.batch("Memory: 2010/2200 3200/3300");
    assert_eq!(p.unknowns, Some(42500));
    assert_eq!(p.peak_memory_mb, 3050);
    assert_eq!(p.peak_reserved_mb, if cfg!(windows) { 4500 } else { 0 });
    assert!(p.first_solve_over);
    p.batch("Number of degrees of freedom solved for: 200000");
    assert!(!p.first_solve_over);
    p.batch("Information: PARDISO is switching to out-of-core mode.");
    p.batch("    22  3e-7  0.0001");
    assert_eq!(p.iterations, 0);
    p.batch("Iter      SolEst      Damping");
    p.batch("    15  3e-7  0.0001");
    assert_eq!(p.iterations, 15);
    assert!(p.on_disk);
    p.batch("Ended at 2026-12-22 18:00:00.");
    assert_eq!(p.done, 1);
}

#[test]
fn inspection_and_solve_have_different_success_markers() {
    let mut logs = Logs::new("sweep");
    for line in
        ["[parameter] length=60[mm]", "[study] std1 sweep 8", "[study] std2 eigen 1", "[file] field 1.png", "[gpu] ok"]
    {
        logs.progress.script(line);
    }
    let model = logs.inspection().unwrap();
    assert_eq!(model.studies[1].kind, "eigen");
    assert_eq!(model.studies[0].steps, 8);
    assert!(model.gpu);
    assert_eq!(model.files, ["field 1.png"]);
    assert!(logs.success(&[]).is_err());
    logs.progress.batch("Error running java class.");
    logs.progress.batch("Two exports of the model write field.png.");
    assert!(logs.inspection().unwrap_err().contains("Two exports"));
}

#[test]
fn marker_is_a_whole_line_and_config_values_must_match() -> io::Result<()> {
    let folder = tempfile::tempdir()?;
    let mut logs = Logs::new("images");
    fs::write(folder.path().join(SCRIPT_LOG), "[config] [length=60[mm], hmax=3[mm]]\nNOT ALL DONE\n")?;
    logs.read(folder.path(), true)?;
    assert!(logs.success(&[]).is_err());
    logs.progress.batch("Generating image");
    logs.progress.batch("Generating image");
    assert_eq!(logs.progress.done, 1);
    logs.progress.script("ALL DONE");
    assert!(logs.success(&[("hmax".into(), "3[mm]".into())]).is_ok());
    assert!(logs.success(&[("max".into(), "3[mm]".into())]).is_err());
    logs.progress.batch("Returned solution is not converged.");
    assert!(logs.success(&[]).unwrap_err().contains("did not converge"));
    Ok(())
}
