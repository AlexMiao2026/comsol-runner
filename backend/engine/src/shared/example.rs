//! A small database for tests: one job that is done, and a batch of three of which one runs.

use super::database;
use rusqlite::Connection;

pub fn database() -> Connection {
    let db = database::for_test();
    fill(&db);
    db
}

pub fn fill(db: &Connection) {
    db.execute_batch(
        r#"
        INSERT INTO machine (id, name, comsol_path, job_folder, system, chip, cores, memory_mb, gpu_name, gpu_memory_mb, core_limit, memory_limit_mb)
          VALUES ('win', 'Windows', 'C:\COMSOL64', 'D:\comsol-jobs', 'Windows 11', 'Core i9', 24, 65277, 'RTX 4090', 24564, 24, 53248);
        INSERT INTO submission (id, name, project, agent, machine_id, folder, submitted_at) VALUES
          (1, 'Blade modes', 'fan-noise', 'Claude Code', 'win', 'D:\comsol-jobs\J1', 1000),
          (2, 'Clip stiffness', 'snap-clip', 'Codex', 'win', 'D:\comsol-jobs\J2', 2000);
        INSERT INTO job (id, submission_id, run, name, script, kind, gpu_able, params, setup, fingerprint, state, place, ended_at) VALUES
          ('J1', 1, 0, 'Blade modes', 'Blade.java', 'eigen', 0, '{}', 's1', 'f1', 'done', 1, 90000),
          ('J2.1', 2, 1, 'Clip stiffness', 'Clip.java', 'load', 1, '{"gap": "0.4[mm]", "mesh": "coarse"}', 's2', 'f2', 'done', 2, 95000),
          ('J2.2', 2, 2, 'Clip stiffness', 'Clip.java', 'load', 1, '{"gap": "0.6[mm]", "mesh": "coarse"}', 's3', 'f3', 'running', 3, NULL),
          ('J2.3', 2, 3, 'Clip stiffness', 'Clip.java', 'load', 1, '{"gap": "0.8[mm]", "mesh": "coarse"}', 's4', 'f4', 'waiting', 4, NULL);
        INSERT INTO attempt (id, job_id, number, machine_id, why, cores, memory_mb, memory_from, gpu, started_at, stage, steps_done, steps_total, percent, ended_at) VALUES
          (1, 'J1', 1, 'win', 'free', 8, 4000, 'test', 0, 30000, 'check', 20, 20, 100, 90000),
          (2, 'J2.1', 1, 'win', 'free', 8, 10000, 'test', 0, 40000, 'check', 10, 10, 100, 95000),
          (3, 'J2.2', 1, 'win', 'free', 8, 10000, 'test', 0, 50000, 'run', 4, 10, 40, NULL);
        INSERT INTO warning (attempt_id, code, title, advice, raised_at) VALUES (3, 'slow', 'Takes longer than usual.', 'Wait.', 60000);
        INSERT INTO file (submission_id, category, path, job_id, source, state, bytes, sha256) VALUES
          (1, 'original', 'Blade.java', NULL, 'D:\fan\Blade.java', 'ready', 1048576, 'a'),
          (1, 'results', 'modes.csv', 'J1', NULL, 'ready', 3145728, 'b'),
          (2, 'original', 'Clip.java', NULL, 'D:\clip\Clip.java', 'ready', 1048576, 'c'),
          (2, 'results', 'J2.1/force.csv', 'J2.1', NULL, 'ready', 1048576, 'd'),
          (2, 'results', 'J2.2/force.csv', 'J2.2', NULL, 'ready', 1048576, 'e');
        "#,
    )
    .unwrap();
}
