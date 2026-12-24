use super::*;
use crate::engine::Engine;
use crate::settings::Computer;
use crate::shared::{example, now};
use comsolq_shared::settings::{Recording, Request as Settings};
use comsolq_shared::{Answer, Call, Request, work::Context};

#[test]
fn recording_changes_validate_persist_and_undo_while_live_usage_remains() -> Result<()> {
    let folder = tempfile::tempdir()?;
    let db = crate::shared::database::open(folder.path())?;
    example::fill(&db);
    let mut engine = Engine::load(db, Computer::read()?)?;
    let request = |enabled, interval| Settings::Record { recording: Recording { enabled, interval } };
    let ask = |engine: &mut Engine, request| engine.answer(Call { who: "owner".into(), command: None, request });
    assert!(matches!(ask(&mut engine, request(true, 6).into())?, Answer::Refused { .. }));
    let Answer::Done { undo: Some(number), .. } = ask(&mut engine, request(false, 10).into())? else {
        panic!("Missing undo number")
    };
    engine.refresh()?;
    assert_eq!(engine.state.recording, Recording { enabled: false, interval: 10 });
    drop(engine);
    let mut restarted = Engine::load(crate::shared::database::open(folder.path())?, Computer::read()?)?;
    assert_eq!(restarted.state.recording, Recording { enabled: false, interval: 10 });
    assert!(restarted.state.machines[0].ram.is_some_and(|r| r.total_mb > r.used_mb && r.used_mb > 0));
    assert!(restarted.state.memory_history.is_empty());
    ask(&mut restarted, Request::Undo { number, context: Context::owner() })?;
    restarted.refresh()?;
    assert_eq!(restarted.state.recording, Recording::default());
    assert_eq!(restarted.state.memory_history["win"].len(), 1);
    Ok(())
}

#[test]
fn fresh_samples_only_survive_restart_and_expire_when_paused() -> Result<()> {
    let mut db = example::database();
    let mut state = State { machines: crate::settings::read(&db, &Computer::read()?)?, ..State::default() };
    let start = now();
    let mut recorder = Recorder::load(&db, &mut state, start)?;
    let first = Ram { at_ms: start, used_mb: 10_000, total_mb: 16_000, pressure: Pressure::Hold };
    for (offset, online) in [(0, true), (0, true), (4000, true), (5000, true), (10000, false), (17000, true)] {
        state.machines[0].online = online;
        state.machines[0].ram = Some(Ram { at_ms: start + offset, ..first });
        recorder.observe(&mut state);
    }
    assert_eq!(recorder.pending.len(), 3);
    state.now = (start + 21000) as f64 / 1000.;
    assert_eq!(recorder.delay(&state, Duration::from_secs(2)), Duration::from_secs(1));
    recorder.save_due(&mut db, &mut state, start + BATCH)?;
    assert!(recorder.pending.is_empty());
    let mut copy = State::default();
    let mut recorder = Recorder::load(&db, &mut copy, start + BATCH)?;
    assert_eq!(copy.memory_history, state.memory_history);
    assert_eq!(copy.memory_history["win"][0], first.sample());
    copy.recording.enabled = false;
    recorder.save_due(&mut db, &mut copy, start + RETENTION + MINUTE)?;
    assert!(copy.memory_history["win"].is_empty());
    assert!(!db.prepare("SELECT 1 FROM memory_sample")?.exists([])?);
    Ok(())
}

#[test]
fn a_day_of_two_second_samples_keeps_the_original_windows_pressure_spike() {
    let mut data: Vec<_> = (0..=RETENTION).step_by(2000).map(|t| (t, 30_000, 32_768, Pressure::Hold)).collect();
    let spike = (3_004_000, 19_000, 32_768, Pressure::Stop);
    data[(spike.0 / 2000) as usize] = spike;
    compact(&mut data, RETENTION);
    assert!(data.len() < 680, "{} stored peaks", data.len());
    assert!(data.contains(&spike));
    assert_eq!(data.last().unwrap().0, RETENTION);
    assert!(data.windows(2).all(|pair| pair[0].0 < pair[1].0));
    for minutes in [15, 60, 240, 1440] {
        let span = minutes * MINUTE;
        let mut bars = [false; 72];
        for sample in &data {
            let age = RETENTION - sample.0;
            if age < span {
                bars[(72 * age / span) as usize] = true;
            }
        }
        assert!(bars.into_iter().all(|present| present), "gap in {minutes} minutes");
    }
}
