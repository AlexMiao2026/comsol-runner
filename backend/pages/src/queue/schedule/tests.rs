use super::*;
use crate::example::Example;
use crate::queue::{LaneHeight, QueueIntent};
use crate::shared::Next;
use comsolq_shared::queue::{JobState, Timeline};

const BASE: i64 = 1_700_000_000_000;

fn view(page: &mut Memory, state: &State) -> Schedule {
    page.view(state).schedule
}

fn record(id: &str, start: i64, end: i64, cores: u32) -> RunRecord {
    RunRecord {
        python: false,
        experiment: None,
        id: id.into(),
        name: "Fan cover".into(),
        project: "fan-noise".into(),
        source: String::new(),
        machine: "win".into(),
        machine_name: "Desktop".into(),
        machine_cores: None,
        system: Some("Windows".into()),
        priority: None,
        cores: Some(cores),
        start_ms: Some(BASE + start),
        end_ms: BASE + end,
        state: JobState::Done,
        replay: true,
    }
}

fn history(runs: Vec<RunRecord>) -> State {
    State {
        now: runs.iter().map(|r| r.end_ms).max().unwrap_or(BASE) as f64 / 1000.0,
        timeline: Timeline { total: runs.len() as u64, runs },
        ..State::default()
    }
}

fn bands(schedule: &Schedule, id: &str) -> Vec<(u32, u32)> {
    schedule.lanes.iter().flat_map(|lane| &lane.clips).filter(|c| c.job == id).map(|c| (c.top, c.rows)).collect()
}

// Keep the full Cargo test names stable for existing exact filters.
include!("tests/machines.rs");
include!("tests/zoom.rs");
include!("tests/tracks.rs");
include!("tests/idle_time.rs");
