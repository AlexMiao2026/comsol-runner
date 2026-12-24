//! Timing and process fixtures for the 48-job exercise. No host memory pressure is needed.
use super::STATUS;
use std::io::{self, Write};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};
use std::{env, fs, thread};

pub struct Scenario {
    home: PathBuf,
    pub tag: u32,
    delay: Duration,
    hold: bool,
    dependent: Option<Child>,
}

impl Scenario {
    pub fn read(source: &str, steps: u32) -> io::Result<Option<Self>> {
        let Some(line) = source.lines().find_map(|s| s.strip_prefix("//LAB ")) else {
            return Ok(None);
        };
        let invalid = || io::Error::other("Invalid scenario.");
        let words: Vec<_> = line.split_whitespace().collect();
        let [tag, ms, gate] = words.as_slice() else { return Err(invalid()) };
        let tag = tag.parse().ok().filter(|n| (1..=48).contains(n)).ok_or_else(invalid)?;
        let ms: u64 = ms.parse().ok().filter(|n| (1..=1_800_000).contains(n)).ok_or_else(invalid)?;
        if env::var("COMSOLQ_LAB").as_deref() != Ok("replay") || !matches!(*gate, "hold" | "run") {
            return Err(invalid());
        }
        let home = super::replay_home()?.ok_or_else(invalid)?;
        let dependent = if tag == 40 {
            Some(
                Command::new(env::current_exe()?)
                    .arg("--dependent")
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn()?,
            )
        } else {
            None
        };
        Ok(Some(Self { home, tag, delay: Duration::from_millis(ms) / steps, hold: *gate == "hold", dependent }))
    }

    pub fn step(&self, step: u32) -> io::Result<()> {
        let gate = if matches!(self.tag, 15 | 40 | 42 | 43) { 1 } else { 2 };
        let advance = self.tag == 39 && step == 3;
        let waiting = self.hold && (step == gate || advance);
        let started = Instant::now();
        if waiting && !advance {
            let pid = std::process::id();
            let child = self.dependent.as_ref().map_or(0, Child::id);
            let mut file = fs::File::create_new(self.home.join(format!("ready-{}-{pid}", self.tag)))?;
            writeln!(file, "{} {child}", self.tag)?;
        }
        let release = if self.tag == 39 && step == gate {
            self.home.join("advance-39")
        } else if self.tag == 43 {
            self.home.join(format!("retry-{}", std::process::id()))
        } else {
            self.home.join(format!("release-{}", self.tag))
        };
        let mut buffer = Vec::<u8>::new();
        let baseline = self.home.join(format!("baseline-{}", std::process::id()));
        loop {
            if stopped() || (waiting && release.try_exists()?) {
                return Ok(());
            }
            if waiting && self.tag == 40 && buffer.is_empty() && baseline.try_exists()? {
                // One small allocation for the independent working-set check. Never grow it again.
                buffer.resize(32 * 1024 * 1024, 0x55);
            }
            std::hint::black_box(&buffer);
            let left = if waiting {
                Duration::from_secs(2400)
                    .checked_sub(started.elapsed())
                    .ok_or_else(|| io::Error::other("Gate timed out."))?
            } else {
                self.delay.saturating_sub(started.elapsed())
            };
            if left.is_zero() {
                return Ok(());
            }
            // Keep a model step interruptible by COMSOL's normal stop file.
            thread::park_timeout(left.min(Duration::from_millis(200)));
        }
    }
}

impl Drop for Scenario {
    fn drop(&mut self) {
        if let Some(mut child) = self.dependent.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

fn stopped() -> bool {
    fs::read_to_string(STATUS).is_ok_and(|s| s.trim() == "Stop 100")
}
