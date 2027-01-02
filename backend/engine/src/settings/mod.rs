mod computer;
mod manage;
mod paths;
pub(crate) mod probe;
pub(crate) mod python;
mod record;
pub mod recording;
mod topology;

pub use manage::{Prepared, Source, commit, prepare, resolve};
pub use paths::isolated_folder;
pub use probe::describe;

use record::Record;

pub use computer::Computer;

use crate::shared::history::{self, By};
use crate::shared::{Result, now, seconds};
use comsolq_shared::settings::{Change, GpuCard, MAX_BUDGET_GB, Machine, Thresholds, Usage, budget_ceiling};
use comsolq_shared::{Answer, words};
use rusqlite::types::Value as Column;
use rusqlite::{Connection, Row, Transaction, params};
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::path::Path;

pub(crate) fn project_codes(db: &Connection) -> Result<BTreeMap<String, String>> {
    let mut query = db.prepare_cached("SELECT code, name FROM project_registry")?;
    Ok(query.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?.collect::<rusqlite::Result<_>>()?)
}

pub(crate) fn machine_codes(db: &Connection) -> Result<BTreeMap<String, String>> {
    let mut query = db.prepare_cached("SELECT id, code FROM machine WHERE removed_at IS NULL")?;
    Ok(query.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?.collect::<rusqlite::Result<_>>()?)
}

pub const KIND: &str = "machine";
/// What a change can set. The names stand in the history as well.
const CHANGEABLE: [&str; 8] = [
    "core_limit",
    "memory_limit_mb",
    "memory_hold_percent",
    "memory_freeze_percent",
    "memory_stop_percent",
    "gpu_allowed",
    "disk_keep_mb",
    "paused_by",
];

/// Refresh only observed hardware. Never replace paths or raise limits on reconnect.
pub(crate) fn connected(db: &Connection, id: &str, info: probe::Description) -> Result<()> {
    let mut saved = Record::get(db, id)?.ok_or("Missing computer.")?;
    if saved.address.is_none() || saved.info.folder != info.folder || saved.info.comsol != info.comsol {
        return Err("The helper does not use the registered folders.".into());
    }
    saved.refresh(info, true);
    saved.save(db)
}

/// Refresh hardware without reducing an intentional RAM overbooking.
pub fn register(db: &mut Connection, computer: &Computer) -> Result<()> {
    let info = probe::description(computer);
    let id = computer::id();
    let record = match Record::get(db, id)? {
        Some(mut saved) => {
            if saved.address.is_some() {
                return Err("A different computer already uses the local ID.".into());
            }
            saved.refresh(info, true);
            saved
        }
        None => Record::new(id.into(), computer::name().into(), None, info),
    };
    record.save(db)
}

/// This computer first, then the others by name.
pub fn read(db: &Connection, computer: &Computer) -> Result<Vec<Machine>> {
    let mut query =
        db.prepare_cached("SELECT * FROM machine WHERE removed_at IS NULL ORDER BY address IS NOT NULL, name")?;
    let mut machines = query.query_map([], machine)?.collect::<rusqlite::Result<Vec<_>>>()?;
    for machine in machines.iter_mut().filter(|m| m.address.is_some()) {
        machine.helper = crate::bridge::lifecycle::state(db, &machine.id)?;
    }
    update_usage(&mut machines, computer);
    Ok(machines)
}

pub fn update_usage(machines: &mut [Machine], computer: &Computer) {
    for machine in machines.iter_mut().filter(|m| m.address.is_none()) {
        machine.core_groups.clone_from(&computer.core_groups);
        (machine.disk, machine.disk_total) = computer.disk(Path::new(&machine.folder));
        machine.others = computer.in_use();
        machine.others.cores = (machine.others.cores - machine.ours.cores).max(0.);
        machine.others.memory = (machine.others.memory - machine.ours.memory).max(0.);
    }
}

fn gb(mb: u32) -> u32 {
    (f64::from(mb) / 1024.0).round() as u32
}

fn machine(row: &Row) -> rusqlite::Result<Machine> {
    let record = Record::read(row)?;
    let info = record.info;
    Ok(Machine {
        id: record.id,
        name: record.name,
        // A successful one-shot SSH check is not a live helper connection.
        online: record.address.is_none(),
        helper: None,
        address: record.address,
        system: info.system,
        core_groups: Vec::new(),
        chip: info.chip,
        cores: info.cores,
        core_limit: record.core_limit,
        memory: gb(info.memory_mb),
        memory_mb: info.memory_mb,
        ram: None,
        commit: None,
        cpu_load: None,
        gpu_load: None,
        memory_limit: gb(record.memory_limit_mb).min(budget_ceiling(gb(info.memory_mb))),
        probe_memory: None,
        thresholds: record.thresholds,
        recording: comsolq_shared::settings::Recording {
            enabled: row.get("recording_enabled")?,
            interval: row.get("recording_interval")?,
        },
        gpu: info.gpu.map(|(name, mb)| GpuCard { name, memory: gb(mb) }),
        gpu_allowed: record.gpu_allowed,
        disk: 0.0,
        disk_total: 0.0,
        disk_keep: gb(record.disk_keep_mb),
        comsol: info.comsol,
        version: info.version,
        folder: info.folder,
        paused: record.paused_by.is_some(),
        last_seen: record.seen_at.map_or(0.0, seconds),
        ours: Usage::default(),
        gpu_in_use: false,
        others: Usage::default(),
    })
}

pub fn change(db: &mut Connection, by: By, machine: &str, change: &Change) -> Result<Answer> {
    let tx = db.transaction()?;
    let Some(saved) = Record::get(&tx, machine)?.filter(|row| row.removed_at.is_none()) else {
        return Ok(Answer::refused(format!("There is no computer \"{machine}\".")));
    };
    if *change == Change::default() {
        return Ok(Answer::refused("Nothing was named that should change."));
    }
    if let Some(why) = refused(&saved, change) {
        return Ok(Answer::refused(why));
    }
    let before = apply_limits(&tx, by, &saved, change)?;
    let text = sentences(&saved, change).join(" ");
    let number = history::record(&tx, by, KIND, &text, Some(&before))?;
    tx.commit()?;
    Ok(Answer::done(text, Some(number)))
}

fn apply_limits(tx: &Transaction, by: By, has: &Record, change: &Change) -> Result<Value> {
    let machine = &has.id;
    let mut before = Map::from_iter([("machine".to_owned(), Value::from(machine.as_str()))]);
    for (column, value) in values(change, by.who) {
        let old: Column =
            tx.query_row(&format!("SELECT {column} FROM machine WHERE id = ?"), [machine], |row| row.get(0))?;
        tx.execute(&format!("UPDATE machine SET {column} = ? WHERE id = ?"), params![value, machine])?;
        before.insert(
            column.into(),
            match old {
                Column::Integer(number) => number.into(),
                Column::Text(text) => text.into(),
                _ => Value::Null,
            },
        );
    }
    if change.paused == Some(false) {
        tx.execute(
            "INSERT OR REPLACE INTO setting(name,value)
                    SELECT 'resumed:'||?1,cast(coalesce(max(id),0) AS TEXT) FROM attempt WHERE machine_id=?1",
            [machine],
        )?;
    }
    Ok(before.into())
}

fn validate_memory(current: Thresholds, change: &Change) -> Result<()> {
    if change.memory_limit.is_some_and(|gb| !(1..=MAX_BUDGET_GB).contains(&gb)) {
        return Err(format!("Choose a RAM budget from 1 to {MAX_BUDGET_GB} GB.").into());
    }
    Thresholds {
        memory_hold_percent: change.memory_hold_percent.unwrap_or(current.memory_hold_percent),
        memory_freeze_percent: change.memory_freeze_percent.unwrap_or(current.memory_freeze_percent),
        memory_stop_percent: change.memory_stop_percent.unwrap_or(current.memory_stop_percent),
    }
    .validate()?;
    Ok(())
}

fn refused(has: &Record, change: &Change) -> Option<String> {
    let name = &has.name;
    let ceiling = budget_ceiling(gb(has.info.memory_mb));
    if change.core_limit.is_some_and(|n| n == 0 || n > has.info.cores) {
        Some(format!("{name} has 1 to {} to give.", words::plural(has.info.cores, "core")))
    } else if let Some(gb) = change.memory_limit
        && gb > ceiling
    {
        Some(format!("Jobs on {name} can book at most {ceiling} GB (1.5 times installed RAM)."))
    } else if let Err(error) = validate_memory(has.thresholds, change) {
        Some(error.to_string())
    } else if change.gpu_allowed == Some(true) && has.info.gpu.is_none() {
        Some(format!("{name} has no GPU that COMSOL can use."))
    } else {
        None
    }
}

fn values(change: &Change, who: &str) -> Vec<(&'static str, Column)> {
    let number = |n: u32| Column::Integer(n.into());
    let [cores, memory, hold, freeze, stop, gpu, disk, paused] = CHANGEABLE;
    [
        change.core_limit.map(|n| (cores, number(n))),
        change.memory_limit.map(|gb| (memory, number(gb * 1024))),
        change.memory_hold_percent.map(|n| (hold, number(n))),
        change.memory_freeze_percent.map(|n| (freeze, number(n))),
        change.memory_stop_percent.map(|n| (stop, number(n))),
        change.gpu_allowed.map(|on| (gpu, number(on.into()))),
        change.disk_keep.map(|gb| (disk, number(gb.saturating_mul(1024)))),
        change.paused.map(|on| (paused, if on { Column::Text(who.into()) } else { Column::Null })),
    ]
    .into_iter()
    .flatten()
    .collect()
}

fn sentences(Record { name, .. }: &Record, change: &Change) -> Vec<String> {
    [
        change.core_limit.map(|n| format!("Jobs may use {} on {name}.", words::plural(n, "core"))),
        change.memory_limit.map(|gb| format!("Jobs may book {gb} GB on {name}.")),
        change.memory_hold_percent.map(|n| format!("Hold new jobs above {n}% system RAM on {name}.")),
        change.memory_freeze_percent.map(|n| format!("Freeze over-budget jobs above {n}% system RAM on {name}.")),
        change.memory_stop_percent.map(|n| format!("Stop over-budget jobs above {n}% system RAM on {name}.")),
        change.gpu_allowed.map(|on| {
            if on {
                format!("COMSOL may use the GPU of {name}.")
            } else {
                format!("COMSOL leaves the GPU of {name} alone.")
            }
        }),
        change.disk_keep.map(|gb| format!("{gb} GB stay free on {name}.")),
        change.paused.map(|on| {
            if on {
                format!("{name} takes no new jobs. Running ones go on.")
            } else {
                format!("{name} takes jobs again.")
            }
        }),
    ]
    .into_iter()
    .flatten()
    .collect()
}

pub fn undo(tx: &Transaction, before: &Value) -> Result<String> {
    if let Some(saved) = before.get("recording") {
        let id =
            before["machine"].as_str().ok_or("This queue-wide recording change predates per-computer settings.")?;
        return recording::restore(tx, id, serde_json::from_value(saved.clone())?);
    }
    if before.get("saved").is_some() {
        return manage::undo(tx, before);
    }
    let machine = before["machine"].as_str().ok_or("the change names no computer")?;
    for column in CHANGEABLE {
        let Some(old) = before.get(column) else { continue };
        let old = match old {
            Value::Number(number) => Column::Integer(number.as_i64().ok_or("the old value is no whole number")?),
            Value::String(text) => Column::Text(text.clone()),
            _ => Column::Null,
        };
        tx.execute(&format!("UPDATE machine SET {column} = ? WHERE id = ?"), params![old, machine])?;
    }
    let restored = Record::get(tx, machine)?.ok_or("Missing computer.")?;
    restored.thresholds.validate()?;
    let name = restored.name;
    Ok(format!("The settings of {name} are as before."))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shared::example;

    const OWNER: By = By { who: "owner", command: None };

    #[test]
    fn code_preferences_list_registered_projects_and_computers() -> Result<()> {
        let db = example::database();
        crate::experiments::register(&db, "FN", "fan-noise")?;
        assert_eq!(project_codes(&db)?["FN"], "fan-noise");
        crate::experiments::set_machine(&db, "win", "W2")?;
        assert_eq!(machine_codes(&db)?["win"], "W2");
        assert_eq!(machine_codes(&db)?.len(), 1);
        Ok(())
    }

    fn limits(db: &Connection) -> (u32, u32, bool, Option<String>) {
        db.query_row(
            "SELECT core_limit, memory_limit_mb, gpu_allowed, paused_by FROM machine WHERE id = 'win'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .unwrap()
    }

    #[test]
    fn a_change_is_one_step_and_so_is_taking_it_back() {
        let mut db = example::database();
        let was = limits(&db);
        let all = Change {
            core_limit: Some(20),
            memory_limit: Some(64),
            gpu_allowed: Some(false),
            paused: Some(true),
            ..Change::default()
        };
        let Answer::Done { message, undo: Some(number) } = change(&mut db, OWNER, "win", &all).unwrap() else {
            panic!("not done")
        };
        assert_eq!(
            message,
            "Jobs may use 20 cores on Windows. Jobs may book 64 GB on Windows. COMSOL leaves the GPU of Windows alone. Windows takes no new jobs. Running ones go on."
        );
        assert_eq!(limits(&db), (20, 65_536, false, Some("owner".into())));

        history::undo(&mut db, OWNER, number, &comsolq_shared::work::Context::owner(), |tx, _, before| {
            undo(tx, before)
        })
        .unwrap();
        assert_eq!(limits(&db), was);
    }

    #[test]
    fn nothing_changes_when_a_part_is_not_possible() {
        let mut db = example::database();
        let was = limits(&db);
        for wrong in [
            Change { core_limit: Some(25), paused: Some(true), ..Change::default() },
            Change { core_limit: Some(0), ..Change::default() },
            Change { memory_hold_percent: Some(95), memory_limit: Some(70), ..Change::default() },
            Change { memory_freeze_percent: Some(98), ..Change::default() },
            Change { memory_stop_percent: Some(0), ..Change::default() },
            Change { memory_stop_percent: Some(101), ..Change::default() },
            Change { memory_limit: Some(MAX_BUDGET_GB + 1), ..Change::default() },
            Change::default(),
        ] {
            assert!(matches!(change(&mut db, OWNER, "win", &wrong).unwrap(), Answer::Refused { .. }), "{wrong:?}");
        }
        assert!(matches!(
            change(&mut db, OWNER, "lab", &Change { paused: Some(true), ..Change::default() }).unwrap(),
            Answer::Refused { .. }
        ));
        assert_eq!(limits(&db), was);
    }

    #[test]
    fn a_restart_keeps_what_the_owner_has_set() {
        let mut db = crate::shared::database::for_test();
        let mut computer = Computer::read().unwrap();
        computer.cores = 24;
        computer.memory_mb = 64 * 1024;
        register(&mut db, &computer).unwrap();
        for (gb, accepted) in [(96, true), (97, false)] {
            let change_budget = Change { memory_limit: Some(gb), ..Change::default() };
            assert_eq!(
                matches!(change(&mut db, OWNER, computer::id(), &change_budget).unwrap(), Answer::Done { .. }),
                accepted
            );
        }
        let limit = Change {
            core_limit: Some(20),
            memory_limit: Some(70),
            memory_hold_percent: Some(88),
            memory_freeze_percent: Some(93),
            memory_stop_percent: Some(98),
            ..Change::default()
        };
        assert!(matches!(change(&mut db, OWNER, computer::id(), &limit).unwrap(), Answer::Done { .. }));
        register(&mut db, &computer).unwrap();
        assert_eq!(read(&db, &computer).unwrap()[0].core_limit, 20);
        let levels = read(&db, &computer).unwrap()[0].thresholds;
        assert_eq!(
            (levels.memory_hold_percent, levels.memory_freeze_percent, levels.memory_stop_percent),
            (88, 93, 98)
        );
        assert_eq!(read(&db, &computer).unwrap()[0].memory_limit, 70);
        computer.cores = 16;
        register(&mut db, &computer).unwrap();
        assert_eq!(read(&db, &computer).unwrap()[0].core_limit, 16);
    }
}
