//! A stand-in for COMSOL in disposable test homes. Build with cargo build -p comsolq-engine --example replay.
//! Point COMSOLQ_REPLAY at the absolute path of this executable. The job must run inside COMSOLQ_HOME.
//! Copy a script such as docs/agents/TipSweep.java, then add one optional line: //REPLAY slow, fail,
//! compile-error, missing, empty, blank, no-numbers, no-marker, no-size, converge, nonconverge, disk, memory or cpu.
//! A model fixture is a text file with RunModel's [parameter], [study], [file] and [gpu] lines.

#[path = "replay/scenario.rs"]
mod scenario;

use comsolq_engine::runs::command::{BATCH_LOG, SAVED_MODEL, STATUS, replay_home};
use comsolq_engine::runs::outputs;
use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;
use std::{env, fs, io, thread};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let home = replay_home()?.ok_or("Set COMSOLQ_HOME and COMSOLQ_REPLAY for the test.")?;
    if !env::current_dir()?.canonicalize()?.starts_with(home) {
        return Err("Run replay only inside COMSOLQ_HOME.".into());
    }
    let args: Vec<_> = env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("--dependent") if env::var("COMSOLQ_LAB").as_deref() == Ok("replay") => {
            thread::park_timeout(Duration::from_secs(2400));
        }
        Some("--compile") => {
            let source = local(args.last().unwrap())?;
            let text = fs::read_to_string(&source)?;
            if scenario(&text) == "compile-error" {
                return Err("The script does not compile.".into());
            }
            // Keep the fixture with the class so tests also exercise copying a compiled snapshot.
            let mut class = File::create_new(source.with_extension("class"))?;
            class.write_all(&[0xca, 0xfe, 0xba, 0xbe])?;
            class.write_all(text.as_bytes())?;
        }
        Some("--batch") => {
            let log = local(value(&args, "-batchlog")?)?;
            if log != Path::new(BATCH_LOG) {
                return Err("Expected the batch log in the run folder.".into());
            }
            let input = value(&args, "-inputfile")?;
            let class = local(input)?;
            let bytes = fs::read(&class)?;
            let script =
                std::str::from_utf8(bytes.strip_prefix(&[0xca, 0xfe, 0xba, 0xbe]).ok_or("Expected a class.")?)?;
            let start = args.iter().position(|arg| arg == "-inputfile").unwrap() + 2;
            let mut log = File::create_new(log)?;
            writeln!(log, "Running: {input}")?;
            let params = &args[start..];
            let measure = args.iter().any(|arg| arg == "-nosave");
            if measure && (value(&args, "-np")? != "2" || params.iter().any(|p| p == "gpu=on")) {
                return Err("A measurement needs two cores and the CPU solver.".into());
            }
            if class == Path::new("RunModel.class") {
                let model = fs::read_to_string(local(params.first().ok_or("Missing model.")?)?)?;
                let study = params.get(1).ok_or("Missing study.")?;
                if study == "look" {
                    for line in model.lines().filter(|s| s.starts_with('[')) {
                        println!("{line}");
                    }
                    return Ok(());
                }
                solve(&mut log, &model, Some(study), &params[2..], measure)?;
            } else {
                solve(&mut log, script, None, params, measure)?;
            }
        }
        _ => return Err("Expected --compile or --batch.".into()),
    }
    Ok(())
}

fn local(path: &str) -> io::Result<PathBuf> {
    let path = Path::new(path);
    let name = path.file_name().ok_or_else(|| io::Error::other("Expected a file."))?;
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty())
        && parent.canonicalize()? != env::current_dir()?.canonicalize()?
    {
        return Err(io::Error::other("Expected a file in the run folder."));
    }
    if Path::new(name).is_symlink() {
        return Err(io::Error::other("Replay files cannot be links."));
    }
    Ok(name.into())
}

fn value<'a>(args: &'a [String], name: &str) -> Result<&'a str, String> {
    args.windows(2).find(|pair| pair[0] == name).map(|pair| pair[1].as_str()).ok_or_else(|| format!("Missing {name}."))
}

fn scenario(text: &str) -> &str {
    text.lines().find_map(|line| line.trim().strip_prefix("//REPLAY ")).unwrap_or("")
}

fn solve(
    log: &mut File,
    source: &str,
    study: Option<&str>,
    params: &[String],
    measure: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let case = scenario(source);
    let gpu = params.iter().any(|p| p == "gpu=on") && case != "cpu";
    let mut files = Vec::new();
    let mut kind = "sweep";
    let mut steps = 8u32;
    for line in source.lines().map(str::trim) {
        let words = line.split_whitespace().collect::<Vec<_>>();
        match words.as_slice() {
            ["//RUN", "out", names @ ..] => files.extend(names.iter().map(|name| name.replace(['*', '?'], "1"))),
            ["//RUN", "kind", name] => kind = name,
            ["[study]", tag, name, n] if Some(*tag) == study => {
                kind = name;
                steps = n.parse()?;
            }
            ["[file]", _, ..] => files.push(line[6..].trim_start().to_owned()),
            _ => {}
        }
    }
    if study.is_none() && kind != "sweep" {
        steps = match kind {
            "images" => files.len() as u32,
            "load" if source.lines().any(|s| s.starts_with("//LAB 15 ")) => 6,
            _ => 1,
        };
    }
    if !(1..=10000).contains(&steps) {
        return Err("Use a fixture with 1 to 10000 steps.".into());
    }
    println!("[config] {{{}}}", params.join(", "));
    println!("[elements] 582\n[steps] {steps}");
    io::stdout().flush()?;
    if case == "fail" {
        writeln!(log, "Error running java class.\nEntity has no selection.")?;
        return Ok(());
    }
    // Shortened forms of the blocks counted by research/measure_history.py.
    if kind == "sweep" {
        writeln!(log, "<---- Stationary Solver 1 in Study 1 ---->")?;
    }
    let scenario = if measure { None } else { scenario::Scenario::read(source, steps)? };
    for step in 1..=steps {
        match kind {
            "sweep" => writeln!(log, "Parameter freq = {} Hz.", step * 50)?,
            "images" => writeln!(log, "Generating image {step}")?,
            "eigen" => writeln!(log, "<---- Eigenvalue Solver 1 in Study 1 ---->")?,
            _ => writeln!(log, "<---- Stationary Solver 1 in Study 1 ---->\nContinuation parameter load = 0.5")?,
        }
        if step == 1 && kind != "images" {
            if case != "no-size" {
                writeln!(log, "Number of degrees of freedom solved for: 3402")?;
            }
            if measure {
                if case == "no-size" {
                    writeln!(log, "Current Progress:  50 % - Matrix factorization")?;
                }
                log.flush()?;
                // A size probe must stop us here. Reaching the next line is a test failure.
                thread::park_timeout(Duration::from_secs(5));
                return Err("The measurement was not stopped before solving.".into());
            }
            if gpu {
                writeln!(log, "GPU device 0:\nUsing cuDSS.")?;
            }
            match case {
                "gpu-memory" if gpu => {
                    writeln!(log, "GPU out of memory.")?;
                    return Ok(());
                }
                "disk" => writeln!(log, "Information: PARDISO is switching to out-of-core mode.")?,
                "converge" | "nonconverge" => writeln!(log, "Iter      SolEst    Damping\n  15      1.2e-2    1")?,
                "memory" => {
                    writeln!(log, "Out of memory.")?;
                    return Ok(());
                }
                _ => {}
            }
        }
        writeln!(log, "Current Progress:  50 % - Matrix factorization\nMemory: 800/950 1200/1300")?;
        log.flush()?;
        // The slow case spaces out actual steps so another process can stop it during a solve.
        if case == "slow" {
            thread::park_timeout(Duration::from_millis(600));
        }
        if let Some(scenario) = &scenario {
            scenario.step(step)?;
        }
        if case == "late-memory" && step == 3 {
            writeln!(log, "Out of memory.")?;
            return Ok(());
        }
        if fs::read_to_string(STATUS).is_ok_and(|s| s.trim() == "Stop 100") || case == "nonconverge" {
            let reason = if case == "nonconverge" { "Failed to find a solution." } else { "Stopped." };
            writeln!(log, "{reason}")?;
            save(source, kind, steps, &files, params)?;
            return Ok(());
        }
        writeln!(log, "Current Progress:  90 % - Solving")?;
        if kind != "sweep" || step == steps {
            writeln!(log, "Ended at 2026-12-22 18:00:00.")?;
        }
    }
    for name in &files {
        outputs::pattern(name)?;
        if case != "missing" {
            result(name, case, scenario.as_ref().map_or(0, |s| s.tag), steps)?;
        }
    }
    if case != "no-marker" {
        println!("ALL DONE");
    }
    save(source, kind, steps, &files, params)?;
    writeln!(log, "Save time: 1 s.\nClass run time: 2 s.")?;
    Ok(())
}

fn result(name: &str, case: &str, tag: u32, steps: u32) -> Result<(), Box<dyn std::error::Error>> {
    let mut file = File::create_new(name)?;
    if case == "empty" {
        return Ok(());
    }
    if name.to_ascii_lowercase().ends_with(".png") {
        let mut encoder = png::Encoder::new(file, 2, 2);
        encoder.set_color(png::ColorType::Grayscale);
        let data = if case == "blank" { [0; 4] } else { [tag as u8, 95, 170, 255] };
        encoder.write_header()?.write_image_data(&data)?;
    } else {
        let header = match tag {
            1..=4 | 15 => "Load step, Displacement (m)",
            5..=8 => "Mode, Frequency (Hz)",
            _ => "Frequency (Hz), Tip displacement (m)",
        };
        writeln!(file, "% {header}")?;
        if case == "transfer" {
            for index in 1..=100_000 {
                writeln!(file, "{index},1.05e-5")?;
            }
        } else if case == "table" {
            let count = if (5..=8).contains(&tag) { 6 } else { steps };
            let stride = if (1..=8).contains(&tag) || tag == 15 { 1 } else { 50 };
            for index in 1..=count {
                writeln!(file, "{},{}", index * stride, tag * 1000 + index * 11)?;
            }
        } else if case != "no-numbers" {
            writeln!(file, "50,1.05e-5\n100,1.1e-5")?;
        }
    }
    Ok(())
}

fn save(source: &str, kind: &str, steps: u32, files: &[String], params: &[String]) -> io::Result<()> {
    let mut model = File::create_new(SAVED_MODEL)?;
    if source.lines().any(|s| s.starts_with("[study] ")) {
        return model.write_all(source.as_bytes());
    }
    writeln!(model, "[study] std1 {kind} {steps}")?;
    for param in params.iter().filter(|s| !s.starts_with("gpu=")) {
        writeln!(model, "[parameter] {param}")?;
    }
    if source.contains("class TipSweep") {
        for (key, default) in [("length", "60[mm]"), ("hmax", "3[mm]")] {
            if !params.iter().any(|s| s.starts_with(&format!("{key}="))) {
                writeln!(model, "[parameter] {key}={default}")?;
            }
        }
    }
    for name in files {
        writeln!(model, "[file] {name}")?;
    }
    if params.iter().any(|s| s == "gpu=on") {
        writeln!(model, "[gpu] ok")?;
    }
    Ok(())
}
