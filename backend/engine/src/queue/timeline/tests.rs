use super::*;
use crate::shared::{example, history::By};
use comsolq_shared::queue::Priority;

const OWNER_CALL: By = By { who: OWNER, command: None };

#[test]
fn imported_experiments_can_enrich_old_runs_but_must_be_consistent() -> Result<()> {
    let mut db = example::database();
    let old = page(&db, 0)?;
    let mut numbered = old.clone();
    numbered.runs[0].experiment =
        Some(comsolq_shared::experiment::Experiment::new("SC".into(), 3, 1, 1, None, None, Some("W".into())));
    import(&mut db, OWNER_CALL, "Other".into(), old.clone())?;
    let (_, enriched) = import(&mut db, OWNER_CALL, "Other".into(), numbered.clone())?;
    let saved = enriched.unwrap();
    assert_eq!(saved.runs.iter().filter(|r| r.experiment.is_some()).count(), 1);
    assert!(import(&mut db, OWNER_CALL, "Other".into(), old)?.1.is_none());
    numbered.runs[0].experiment.as_mut().unwrap().display_id = "SC3.1.2-M".into();
    let (result, _) = import(&mut db, OWNER_CALL, "Another".into(), numbered)?;
    assert!(matches!(result, Answer::Refused { .. }));
    assert_eq!(page(&db, 0)?, saved);
    Ok(())
}

#[test]
fn the_local_index_follows_its_job_even_on_a_cascading_delete() -> Result<()> {
    let mut db = example::database();
    let original = page(&db, 0)?;
    let (_, recent) = import(&mut db, OWNER_CALL, "Other".into(), original.clone())?;
    let recent = recent.unwrap();
    db.execute_batch(
        "UPDATE job SET latest=0 WHERE id='J1';
         UPDATE file SET state='deleted', deleted_at=99000, deleted_by='owner' WHERE submission_id=1;",
    )?;
    assert_eq!(page(&db, 0)?, recent, "neither replacement nor cleaning removes a run");

    // The sizing fixture resets its submissions. Their local index entries must go with them.
    db.execute("DELETE FROM submission", [])?;
    let mut expected = original;
    for run in &mut expected.runs {
        run.source = "Other".into();
    }
    assert_eq!(page(&db, 0)?, expected, "imports with matching IDs remain intact");
    Ok(())
}

#[test]
fn pages_cover_old_and_replaced_runs_with_tied_ends_on_different_sources() -> Result<()> {
    let mut db = example::database();
    db.execute_batch(
        "UPDATE job SET latest=0 WHERE id='J1';
         INSERT INTO machine(id,name,address,comsol_path,job_folder,system,chip,cores,memory_mb,
                             core_limit,memory_limit_mb,removed_at)
             VALUES('lab','Lab','remote','','','macOS','CPU',8,8192,8,8192,92000);
         UPDATE attempt SET machine_id='lab' WHERE job_id='J1';
         UPDATE job SET state='stopped',ended_at=98000 WHERE id='J2.3';",
    )?;
    let original = page(&db, 0)?;
    assert_eq!(original.total, 3);
    let first = &original.runs[0];
    assert_eq!((&*first.machine_name, first.start_ms, first.cores), (UNASSIGNED, None, None));
    assert_eq!((first.machine_cores, first.system.as_deref()), (None, None));
    let last = &original.runs[2];
    assert_eq!((last.machine_cores, last.system.as_deref()), (Some(8), Some("macOS")));
    assert_eq!((&*last.id, &*last.machine, &*last.machine_name), ("J1", "lab", "Lab"));
    assert_eq!((last.start_ms, last.end_ms, last.cores, last.replay), (Some(30000), 90000, Some(8), false));
    let mut runs: Vec<_> = (1..=62).map(|n| RunRecord { id: format!("J{n}"), replay: true, ..last.clone() }).collect();
    runs.sort_by(|a, b| a.id.cmp(&b.id));
    let export = Timeline { total: 62, runs };
    for source in ["A", "B"] {
        let (_, changed) = import(&mut db, OWNER_CALL, source.into(), export.clone())?;
        assert!(changed.is_some());
    }
    let mut all = Vec::new();
    for (offset, count) in [(0, 60), (60, 60), (120, 7), (127, 0), (u64::MAX, 0)] {
        let part = page(&db, offset)?;
        assert_eq!(part.total, 127);
        assert_eq!(part.runs.len(), count);
        all.extend(part.runs);
    }
    assert_eq!(&all[..3], original.runs);
    assert_eq!((&*all[3].source, &*all[65].source), ("A", "B"));
    assert_eq!(all[3].id, last.id);
    assert_eq!(all[65].id, last.id);
    assert!(all[3..].iter().all(|r| r.replay));
    assert!(all[3..].windows(2).all(|p| (&p[0].source, &p[0].id) < (&p[1].source, &p[1].id)));
    let combined = Timeline { total: 127, runs: all };
    let (_, recent) = import(&mut db, OWNER_CALL, "C".into(), combined)?;
    assert_eq!(recent.unwrap().total, 130, "only the three original local jobs are copied");
    let totals = counts(&db)?;
    assert_eq!(totals.all, RunCounts { done: 128, failed: 0, stopped: 2 });
    assert_eq!(totals.projects["fan-noise"].done, 126);
    assert_eq!(totals.projects["snap-clip"], RunCounts { done: 2, failed: 0, stopped: 2 });
    Ok(())
}

#[test]
fn old_exports_can_gain_computer_details_once_without_changing_a_run() -> Result<()> {
    let mut db = example::database();
    let current = page(&db, 0)?;
    let mut old = current.clone();
    for run in &mut old.runs {
        run.machine_cores = None;
        run.system = None;
        run.priority = None;
    }
    let mut copy = |data| import(&mut db, OWNER_CALL, "Other".into(), data);
    let before = copy(old.clone())?.1.unwrap();
    let mut conflict = current.clone();
    conflict.runs[1].name.push('!');
    assert!(matches!(copy(conflict)?.0, Answer::Refused { .. }));
    let mut partial = old.clone();
    partial.runs[0].machine_cores = Some(24);
    let updated = copy(partial)?.1.unwrap();
    let mut expected = before;
    expected.runs[1].machine_cores = Some(24);
    assert_eq!(updated, expected, "the refused import rolled back the first row as well");
    let full = copy(current.clone())?.1.unwrap();
    assert!(full.runs.iter().all(|r| r.priority == Some(Priority::Medium)));
    assert!(full.runs.iter().all(|r| r.machine_cores == Some(24) && r.system.as_deref() == Some("Windows 11")));
    assert_eq!(copy(current.clone())?, (Answer::done("Imported 0 runs from Other.", None), None));
    assert!(copy(old)?.1.is_none());
    let mut different = current.clone();
    different.runs[1].priority = Some(Priority::Low);
    assert!(matches!(copy(different)?.0, Answer::Refused { .. }));
    let mut different = current.clone();
    different.runs[1].machine_cores = Some(12);
    assert!(matches!(copy(different)?.0, Answer::Refused { .. }));
    let mut different = current;
    different.runs[1].system = Some("macOS".into());
    assert!(matches!(copy(different)?.0, Answer::Refused { .. }));
    assert_eq!(page(&db, 0)?, full);
    Ok(())
}

#[test]
fn imports_are_atomic_and_cannot_rewrite_another_run() -> Result<()> {
    let mut db = example::database();
    let original = page(&db, 0)?;
    let guest = By { who: "Codex", command: None };
    let mut reject = |by, source: &str, timeline| -> Result<()> {
        let (answer, recent) = import(&mut db, by, source.into(), timeline)?;
        assert!(matches!(answer, Answer::Refused { .. }) && recent.is_none());
        assert_eq!(page(&db, 0)?, original);
        Ok(())
    };
    reject(guest, "Other", original.clone())?;
    reject(OWNER_CALL, " ", original.clone())?;
    reject(OWNER_CALL, "Attempt 1", original.clone())?;
    reject(OWNER_CALL, "a\nb", original.clone())?;
    reject(OWNER_CALL, "Other", Timeline { total: 3, ..original.clone() })?;
    let mut duplicate = original.clone();
    duplicate.runs[1] = duplicate.runs[0].clone();
    reject(OWNER_CALL, "Other", duplicate)?;
    let edits: [fn(&mut RunRecord); 11] = [
        |r| r.id = "J0".into(),
        |r| r.state = JobState::Waiting,
        |r| r.cores = Some(0),
        |r| r.machine_cores = Some(0),
        |r| r.machine_cores = Some(u32::MAX),
        |r| r.cores = Some(u32::MAX),
        |r| r.system = Some(" ".into()),
        |r| r.machine.clear(),
        |r| r.start_ms = None,
        |r| r.start_ms = Some(r.end_ms + 1),
        |r| r.name = " ".into(),
    ];
    for edit in edits {
        let mut invalid = original.clone();
        edit(&mut invalid.runs[1]);
        reject(OWNER_CALL, "Other", invalid)?;
    }
    let (_, before) = import(&mut db, OWNER_CALL, "Other".into(), original.clone())?;
    let mut conflict = original;
    conflict.runs[0].id = "J5".into();
    conflict.runs[1].end_ms += 1;
    let (refused, _) = import(&mut db, OWNER_CALL, "Other".into(), conflict)?;
    assert!(matches!(refused, Answer::Refused { .. }));
    assert_eq!(page(&db, 0)?, before.unwrap(), "the new J5 rolled back with the conflicting J1");
    Ok(())
}

#[test]
fn range_pages_include_long_runs_and_imports_without_a_list_limit() -> Result<()> {
    let mut db = example::database();
    let sample = page(&db, 0)?.runs.remove(0);
    let mut runs: Vec<_> = (1..=616)
        .map(|i| RunRecord { id: format!("J{i}"), start_ms: Some(100_000), end_ms: 130_000, ..sample.clone() })
        .collect();
    runs.sort_by(|a, b| a.id.cmp(&b.id));
    let (_, changed) = import(&mut db, OWNER_CALL, "Other".into(), Timeline { total: 616, runs })?;
    assert!(changed.is_some());
    let Answer::Report(spans) = periods(&db)? else { panic!() };
    assert_eq!(spans.data, serde_json::json!([[30000, 95000], [100000, 130000]]));
    let mut ids = HashSet::new();
    for (offset, count, more) in [(0, 256, true), (256, 256, true), (512, 104, false)] {
        let Answer::Report(result) = range(&db, 110_000, 115_000, offset)? else { panic!() };
        let page = result.data["runs"].as_array().unwrap();
        assert_eq!(page.len(), count);
        assert_eq!(result.data["more"], more);
        for run in page {
            assert_eq!(run["source"], "Other");
            assert!(ids.insert(run["id"].as_str().unwrap().to_owned()));
        }
    }
    assert_eq!(ids.len(), 616);
    let Answer::Report(gap) = range(&db, 95_001, 99_999, 0)? else { panic!() };
    assert_eq!(gap.data["runs"], serde_json::json!([]));
    let Answer::Report(both) = range(&db, 40_001, 45_000, 0)? else { panic!() };
    assert_eq!(both.data["runs"].as_array().unwrap().len(), 2);
    Ok(())
}
