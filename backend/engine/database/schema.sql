-- COMSOL runner, database of the engine. SQLite 3.37 or later. See README.md in this folder.
-- Times are milliseconds since 1970 in UTC. Sizes are MB unless the name says otherwise.
-- Yes/no columns hold 1 or 0.

-- One row per computer. What it has is read from its system whenever the engine starts or connects. The
-- address, the two folders and how much COMSOL may use are set by the owner.
CREATE TABLE machine (
  id              TEXT PRIMARY KEY,                     -- 'win', 'mac', 'lab-pc'; stays the same when it is renamed
  name            TEXT NOT NULL UNIQUE,
  address         TEXT CHECK (address <> ''),           -- what stands after `ssh`; NULL: this computer
  comsol_path     TEXT NOT NULL,                        -- where COMSOL is installed
  job_folder      TEXT NOT NULL,                        -- where its jobs run
  system          TEXT NOT NULL,                        -- 'Windows 11'
  chip            TEXT NOT NULL,                        -- 'Intel Core i9-14900K'
  cores           INTEGER NOT NULL CHECK (cores > 0),
  memory_mb       INTEGER NOT NULL CHECK (memory_mb > 0),
  gpu_name        TEXT,                                 -- NULL: no GPU that COMSOL can use
  gpu_memory_mb   INTEGER,
  core_limit      INTEGER NOT NULL CHECK (core_limit BETWEEN 1 AND cores),
  memory_limit_mb INTEGER NOT NULL CHECK (memory_limit_mb BETWEEN 1 AND memory_mb),
  gpu_allowed     INTEGER NOT NULL DEFAULT 1 CHECK (gpu_allowed IN (0, 1)),
  disk_keep_mb    INTEGER NOT NULL DEFAULT 10240 CHECK (disk_keep_mb >= 0),  -- below this, no new job starts
  paused_by       TEXT CHECK (paused_by <> ''),         -- NULL: it takes jobs. Otherwise who paused it, as in event.who
  comsol_version  TEXT,
  seen_at         INTEGER,                              -- last sign of life
  removed_at      INTEGER,                              -- no longer in the settings; its past runs stay
  CHECK ((gpu_name IS NULL) = (gpu_memory_mb IS NULL)),
  CHECK (removed_at IS NULL OR address IS NOT NULL)
) STRICT;

CREATE UNIQUE INDEX machine_here ON machine (address IS NULL) WHERE address IS NULL;  -- only one is this computer

-- What an agent handed in with one command: one job, or a batch with a run per file or value.
CREATE TABLE submission (
  id           INTEGER PRIMARY KEY AUTOINCREMENT,       -- 142 is shown as J142, never used twice
  name         TEXT NOT NULL,
  project      TEXT NOT NULL,                           -- nearest folder with an AGENTS.md, or the repository
  agent        TEXT NOT NULL,                           -- 'Claude Code', 'Codex', 'owner'
  session      TEXT,                                    -- the agent's conversation, where its messages go; NULL: not known
  tell         TEXT NOT NULL DEFAULT 'end' CHECK (tell IN ('end', 'first', 'each')),  -- when the agent hears of it
  machine_id   TEXT NOT NULL REFERENCES machine,        -- where the command was typed
  folder       TEXT NOT NULL UNIQUE,                    -- D:\comsol-jobs\J142; still right when the owner chooses another job folder
  submitted_at INTEGER NOT NULL,
  rest_held_at INTEGER                                  -- the first runs failed alike, so the engine paused the others; happens once
) STRICT;

CREATE INDEX submission_project ON submission (project);

-- One run in the queue: what was asked for, and how it ended.
CREATE TABLE job (
  id              TEXT PRIMARY KEY,                     -- 'J141', or 'J142.4' for run 4 of a batch
  submission_id   INTEGER NOT NULL REFERENCES submission ON DELETE CASCADE,
  run             INTEGER NOT NULL CHECK (run >= 0),    -- 0 for a single job
  name            TEXT NOT NULL,
  script          TEXT NOT NULL,                        -- RingSweep.java, plate.mph or sweep.py
  study           TEXT,                                 -- of a model file, the study to solve; NULL for a script
  kind            TEXT NOT NULL CHECK (kind IN ('sweep', 'eigen', 'load', 'images')),
  gpu_able        INTEGER NOT NULL CHECK (gpu_able IN (0, 1)),
  params          TEXT NOT NULL CHECK (json_valid(params)),
  setup           TEXT NOT NULL,                        -- project, script and parameters: finds earlier runs
  fingerprint     TEXT NOT NULL,                        -- SHA-256 of script, inputs, parameters, study, COMSOL version
  latest          INTEGER NOT NULL DEFAULT 1 CHECK (latest IN (0, 1)),  -- 0 once it was run again
  again_of        TEXT REFERENCES job ON DELETE SET NULL,

  state           TEXT NOT NULL DEFAULT 'waiting'
                  CHECK (state IN ('waiting', 'running', 'stopping', 'done', 'failed', 'stopped')),
  priority        INTEGER NOT NULL DEFAULT 2 CHECK (priority IN (1, 2, 3)),  -- high, normal, low
  place           INTEGER NOT NULL,                     -- order within the priority
  asked_machine   TEXT REFERENCES machine,              -- NULL in these four: the engine decides
  asked_cores     INTEGER CHECK (asked_cores > 0),
  asked_memory_mb INTEGER CHECK (asked_memory_mb > 0),
  asked_gpu       INTEGER CHECK (asked_gpu IN (0, 1)),  -- 0: without the GPU, 1: only with it
  keep_model      INTEGER NOT NULL DEFAULT 0 CHECK (keep_model IN (0, 1)),  -- can be changed until the job ends
  paused_by       TEXT CHECK (paused_by <> ''),         -- NULL: may start. Otherwise who holds it back, as in event.who
  paused_why      TEXT,                                 -- the engine's reason, as a sentence
  question_at     INTEGER,                              -- when the agent was asked what to do with it

  elements        INTEGER,                              -- of the mesh, if the script printed them
  unknowns        INTEGER CHECK (unknowns > 0),         -- the largest number in the log, when there are several

  ended_at        INTEGER,
  error_title     TEXT,
  error_detail    TEXT,
  note            TEXT,                                 -- what the owner wrote when stopping it, for the agent

  UNIQUE (submission_id, run),
  CHECK ((state IN ('done', 'failed', 'stopped')) = (ended_at IS NOT NULL)),
  CHECK ((state = 'failed') = (error_title IS NOT NULL)),
  CHECK (asked_gpu IS NULL OR asked_gpu <= gpu_able),
  CHECK (paused_by IS NULL OR state = 'waiting'),
  CHECK (paused_why IS NULL OR paused_by IS NOT NULL)
) STRICT;

CREATE INDEX job_queue ON job (priority, place) WHERE state = 'waiting';
CREATE INDEX job_ended ON job (ended_at) WHERE ended_at IS NOT NULL;
CREATE INDEX job_setup ON job (setup) WHERE state = 'done';
CREATE INDEX job_size ON job (unknowns) WHERE unknowns IS NOT NULL;  -- models of similar size, to estimate memory
-- The same work is not done twice: a second submission finds this row instead. If files of that job
-- were deleted, the engine sets its `latest` to 0 and runs the work again.
CREATE UNIQUE INDEX job_same_work ON job (fingerprint) WHERE latest = 1 AND state NOT IN ('failed', 'stopped');

-- One start of COMSOL: to learn the size of a new model while the job still waits, or to solve it. A
-- job starts again only for the reasons in `requeued_why`.
CREATE TABLE attempt (
  id             INTEGER PRIMARY KEY,
  job_id         TEXT NOT NULL REFERENCES job ON DELETE CASCADE,
  number         INTEGER NOT NULL CHECK (number > 0),
  purpose        TEXT NOT NULL DEFAULT 'solve' CHECK (purpose IN ('size', 'solve')),
  machine_id     TEXT NOT NULL REFERENCES machine,
  why            TEXT NOT NULL,                         -- why it was placed there, as a sentence

  cores          INTEGER NOT NULL CHECK (cores > 0),    -- booked
  memory_mb      INTEGER NOT NULL CHECK (memory_mb > 0),  -- first an estimate, corrected by the two numbers below and when it needs more
  memory_from    TEXT NOT NULL,                         -- 'from 7 earlier runs plus 30%'
  memory_most_mb INTEGER CHECK (memory_most_mb >= memory_mb),  -- the system refuses more; NULL: no such limit there
  gpu            INTEGER NOT NULL CHECK (gpu IN (0, 1)),
  gpu_memory_mb  INTEGER NOT NULL DEFAULT 0,
  expected_s     REAL,                                  -- expected run time, NULL without earlier runs

  started_at     INTEGER NOT NULL,
  pid            INTEGER,                               -- together they find the process again
  pid_started_at INTEGER,
  heard          INTEGER NOT NULL DEFAULT 0,            -- lines of its runner.log taken over so far; after a lost connection it goes on there
  stage          TEXT NOT NULL DEFAULT 'start' CHECK (stage IN ('start', 'run', 'collect', 'check')),
  steps_done     INTEGER NOT NULL DEFAULT 0,
  steps_total    INTEGER,                               -- NULL: the script did not say
  percent        INTEGER CHECK (percent BETWEEN 0 AND 100),
  frozen_at      INTEGER,                               -- paused since then, because memory ran short
  frozen_s       REAL NOT NULL DEFAULT 0,               -- earlier pauses, not counted as run time
  request_mb     INTEGER CHECK (request_mb > 0),        -- observed Windows Commit jump, never a RAM requirement
  first_solve_mb INTEGER CHECK (first_solve_mb > 0),    -- first solve working-set peak since v11, earlier values can include Commit
  peak_memory_mb INTEGER,                               -- most RAM in use
  peak_reserved_mb INTEGER,                             -- most memory that Windows had to reserve for it
  peak_gpu_memory_mb INTEGER,
  used_cudss     INTEGER CHECK (used_cudss IN (0, 1)),  -- the log says that the GPU solver ran
  exit_code      INTEGER,                               -- recorded, never used as a verdict
  ended_at       INTEGER,
  requeued_why   TEXT CHECK (requeued_why IN ('no room', 'out of memory', 'GPU memory', 'restart')),  -- the job waits again; NULL: it does not

  UNIQUE (job_id, number),
  CHECK (ended_at >= started_at),
  CHECK (requeued_why IS NULL OR ended_at IS NOT NULL)
) STRICT;

CREATE UNIQUE INDEX attempt_open ON attempt (job_id) WHERE ended_at IS NULL;
CREATE INDEX attempt_ended ON attempt (machine_id, ended_at) WHERE ended_at IS NOT NULL;
CREATE UNIQUE INDEX attempt_on_gpu ON attempt (machine_id) WHERE gpu = 1 AND ended_at IS NULL;

-- One solved step: a frequency, a load step, an eigenvalue solve.
CREATE TABLE step (
  attempt_id INTEGER NOT NULL REFERENCES attempt ON DELETE CASCADE,
  number     INTEGER NOT NULL CHECK (number > 0),
  ended_at   INTEGER NOT NULL,
  seconds    REAL NOT NULL CHECK (seconds >= 0),
  iterations INTEGER,                                   -- most iterations one of its solves needed
  PRIMARY KEY (attempt_id, number)
) STRICT, WITHOUT ROWID;

-- Something unusual about a running job. Raised once, cleared when it is over.
CREATE TABLE warning (
  attempt_id INTEGER NOT NULL REFERENCES attempt ON DELETE CASCADE,
  code       TEXT NOT NULL CHECK (code IN ('quiet', 'converge', 'gpu', 'disk', 'memory', 'slow')),
  title      TEXT NOT NULL,
  advice     TEXT NOT NULL,
  raised_at  INTEGER NOT NULL,
  cleared_at INTEGER,
  told_at    INTEGER CHECK (told_at >= raised_at),      -- the agent heard of it before the end; NULL: only the final message has it
  PRIMARY KEY (attempt_id, code)
) STRICT, WITHOUT ROWID;

-- What an agent was told about a submission. Written in the same transaction as its cause, so no
-- message is lost. `sent_at` means that it was handed over, `read_at` that the agent has read it.
CREATE TABLE message (
  id            INTEGER PRIMARY KEY AUTOINCREMENT,
  submission_id INTEGER NOT NULL REFERENCES submission ON DELETE CASCADE,
  kind          TEXT NOT NULL CHECK (kind IN ('ended', 'decision', 'warning', 'progress')),
  text          TEXT NOT NULL,                          -- full sentences, without text from COMSOL's log
  created_at    INTEGER NOT NULL,
  way           TEXT CHECK (way IN ('wait', 'woken', 'inbox')),  -- how it got to the agent
  sent_at       INTEGER,
  read_at       INTEGER,
  withdrawn_at  INTEGER,                                -- no longer true, because the owner took a removal back
  CHECK ((way IS NULL) = (sent_at IS NULL)),
  CHECK (read_at IS NULL OR sent_at IS NOT NULL)
) STRICT;

-- One end for each submission, however many runs it has.
CREATE UNIQUE INDEX message_end ON message (submission_id) WHERE kind = 'ended' AND withdrawn_at IS NULL;
CREATE INDEX message_unread ON message (submission_id) WHERE read_at IS NULL AND withdrawn_at IS NULL;

-- Every file in the folder of a submission, in the five categories of the page Files.
CREATE TABLE file (
  submission_id INTEGER NOT NULL REFERENCES submission ON DELETE CASCADE,
  category      TEXT NOT NULL CHECK (category IN ('original', 'results', 'model', 'logs', 'other')),
  path          TEXT NOT NULL,                          -- within the folder of its category: 'tip.csv', in a batch 'J142.4/tip.csv'
  job_id        TEXT REFERENCES job ON DELETE CASCADE,  -- NULL: an original file belongs to all runs
  source        TEXT,                                   -- where an original file was copied from, full path on submission.machine_id
  state         TEXT NOT NULL CHECK (state IN ('expected', 'ready', 'missing', 'bad', 'deleted')),
  bytes         INTEGER CHECK (bytes >= 0),
  sha256        TEXT,                                   -- of original files, results and models
  problem       TEXT,                                   -- why it is bad: empty, blank image, only NaN
  fetched_at    INTEGER,                                -- last time it was copied into a project
  deleted_at    INTEGER,                                -- the same for all files of one cleaning, so it can be undone
  deleted_by    TEXT CHECK (deleted_by <> ''),          -- as in event.who
  PRIMARY KEY (submission_id, category, path),
  CHECK ((category = 'original') = (job_id IS NULL)),
  CHECK ((category = 'original') = (source IS NOT NULL)),
  CHECK (state <> 'ready' OR bytes IS NOT NULL),
  CHECK (state <> 'ready' OR sha256 IS NOT NULL OR category IN ('logs', 'other')),
  CHECK (state <> 'ready' OR bytes > 0 OR category <> 'results'),
  CHECK (state <> 'bad' OR problem IS NOT NULL),
  CHECK ((state = 'deleted') = (deleted_at IS NOT NULL)),
  CHECK ((deleted_at IS NULL) = (deleted_by IS NULL))
) STRICT, WITHOUT ROWID;

-- What takes space, by folder and category.
CREATE INDEX file_kept ON file (submission_id, category, bytes, fetched_at) WHERE state IN ('ready', 'bad');

-- Everything that happened, in order. Never changed, except for the note that it was undone.
CREATE TABLE event (
  id         INTEGER PRIMARY KEY AUTOINCREMENT,         -- also the number for `comsolq undo`
  time       INTEGER NOT NULL,
  who        TEXT NOT NULL,                             -- 'engine', 'owner', or the agent
  kind       TEXT NOT NULL,                             -- submitted, measured, started, stage, warning, ended, told, changed, fetched, cleaned, machine, queue
  text       TEXT NOT NULL,                             -- a full sentence, shown as it is
  command    TEXT,                                      -- the command line, when someone gave one
  before     TEXT CHECK (before IS NULL OR json_valid(before)),  -- old values; NULL: cannot be undone, or no longer
  undone_at  INTEGER
) STRICT;

-- The jobs an event is about: none for a machine, many when one command changes a whole batch.
CREATE TABLE event_job (
  event_id INTEGER NOT NULL REFERENCES event ON DELETE CASCADE,
  job_id   TEXT NOT NULL REFERENCES job ON DELETE CASCADE,
  PRIMARY KEY (event_id, job_id)
) STRICT, WITHOUT ROWID;

CREATE INDEX history_of_job ON event_job (job_id, event_id);

CREATE TABLE setting (
  name  TEXT PRIMARY KEY,                               -- 'queue_paused_by', no row while the queue runs
  value TEXT NOT NULL
) STRICT, WITHOUT ROWID;

-- A folder can be cleaned only when all its jobs have ended.
CREATE TRIGGER file_in_use BEFORE UPDATE OF state ON file
WHEN NEW.state = 'deleted' AND EXISTS (SELECT 1 FROM job WHERE submission_id = NEW.submission_id AND ended_at IS NULL)
BEGIN
  SELECT RAISE(ABORT, 'a job of this folder has not ended');
END;

-- Upgrade from version 1
-- The name on the page can be the same for two different projects.
CREATE TABLE submission_source (
  submission_id INTEGER PRIMARY KEY REFERENCES submission ON DELETE CASCADE,
  root          TEXT NOT NULL                           -- full path of the project at submission
) STRICT;

CREATE INDEX submission_root ON submission_source (root);
CREATE INDEX job_replacements ON job (again_of) WHERE again_of IS NOT NULL;
CREATE INDEX job_live ON job (submission_id) WHERE ended_at IS NULL;
CREATE INDEX job_script_size ON job (script, kind, unknowns) WHERE state = 'done' AND unknowns IS NOT NULL;
CREATE INDEX file_by_job ON file (job_id, category, state) WHERE job_id IS NOT NULL;

-- Only a job with these checked inputs can start.
CREATE TABLE job_input (
  job_id        TEXT PRIMARY KEY REFERENCES job ON DELETE CASCADE,
  class         TEXT NOT NULL,                         -- compiled class or Python script name
  java_io       INTEGER NOT NULL CHECK (java_io IN (0, 1)),
  patterns      TEXT NOT NULL CHECK (json_valid(patterns)),  -- expected output files
  min_memory_mb INTEGER CHECK (min_memory_mb > 0),
  force_stop    INTEGER NOT NULL DEFAULT 0 CHECK (force_stop IN (0, 1))
) STRICT;

-- How to find an attempt again when the engine restarts.
CREATE TABLE run_control (
  attempt_id    INTEGER PRIMARY KEY REFERENCES attempt ON DELETE CASCADE,
  group_name    TEXT NOT NULL,
  folder        TEXT NOT NULL
) STRICT;

PRAGMA user_version = 2;

-- Upgrade from version 2
-- A refusal is evidence of a lower bound, never a measured solver request.
ALTER TABLE attempt ADD COLUMN refused_mb INTEGER CHECK (refused_mb > 0);
ALTER TABLE attempt ADD COLUMN request_ram_mb INTEGER CHECK (request_ram_mb > 0);
ALTER TABLE run_control ADD COLUMN gpu_before_mb INTEGER CHECK (gpu_before_mb >= 0);
ALTER TABLE run_control ADD COLUMN pressure_stop TEXT;
CREATE INDEX job_fingerprint ON job (fingerprint);
CREATE INDEX attempt_request ON attempt (job_id, gpu) WHERE request_mb IS NOT NULL OR requeued_why='GPU memory';

DROP TRIGGER IF EXISTS job_state_order;
-- A late message must not bring an ended job back. Only a job that never started can return.
CREATE TRIGGER job_state_order BEFORE UPDATE OF state ON job
WHEN OLD.state <> NEW.state AND (
  OLD.state || ' ' || NEW.state NOT IN (
    'waiting running', 'waiting failed', 'waiting stopped', 'stopped waiting',
    'running stopping', 'running done', 'running failed', 'running stopped', 'running waiting',
    'stopping done', 'stopping failed', 'stopping stopped')
  OR (OLD.state = 'stopped' AND EXISTS (SELECT 1 FROM attempt WHERE job_id = OLD.id))
)
BEGIN
  SELECT RAISE(ABORT, 'a job cannot change to this state');
END;

PRAGMA user_version = 3;

-- Upgrade from version 3
-- A probe can precede submission. Only a reading from these exact inputs belongs here.
CREATE TABLE mesh (
  fingerprint TEXT PRIMARY KEY,
  unknowns    INTEGER NOT NULL CHECK (unknowns > 0)
) STRICT, WITHOUT ROWID;

PRAGMA user_version = 4;

-- Upgrade from version 4
-- Local rows index the original jobs. Imported rows have no job, file, machine or scheduling rights.
CREATE TABLE timeline (
  source    TEXT NOT NULL,                             -- empty for this queue
  id        TEXT NOT NULL,
  ended_at  INTEGER NOT NULL,
  imported  TEXT CHECK (imported IS NULL OR json_valid(imported)),  -- a RunRecord from the source queue
  PRIMARY KEY (source, id),
  CHECK ((source = '') = (imported IS NULL))
) STRICT, WITHOUT ROWID;
CREATE INDEX timeline_order ON timeline (ended_at DESC, source, id);

INSERT INTO timeline SELECT '', id, ended_at, NULL FROM job WHERE ended_at IS NOT NULL;

CREATE TRIGGER timeline_insert AFTER INSERT ON job WHEN NEW.ended_at IS NOT NULL
BEGIN
  INSERT INTO timeline VALUES ('', NEW.id, NEW.ended_at, NULL);
END;

CREATE TRIGGER timeline_end AFTER UPDATE OF ended_at ON job
WHEN NEW.ended_at IS NOT NULL AND NEW.ended_at IS NOT OLD.ended_at
BEGIN
  INSERT INTO timeline VALUES ('', NEW.id, NEW.ended_at, NULL)
    ON CONFLICT(source,id) DO UPDATE SET ended_at = excluded.ended_at;
END;

-- Undo can restore a stopped job to waiting only if it never started.
CREATE TRIGGER timeline_undo AFTER UPDATE OF ended_at ON job
WHEN NEW.ended_at IS NULL AND OLD.ended_at IS NOT NULL
BEGIN
  DELETE FROM timeline WHERE source = '' AND id = OLD.id;
END;

-- Submission deletion cascades to jobs. Imported rows can share their IDs.
CREATE TRIGGER timeline_delete AFTER DELETE ON job WHEN OLD.ended_at IS NOT NULL
BEGIN
  DELETE FROM timeline WHERE source = '' AND id = OLD.id;
END;

PRAGMA user_version = 5;

-- Upgrade from version 5
-- Change just the column constraint. Dropping the job table would cascade to its attempts and files.
DROP INDEX job_queue;
ALTER TABLE job RENAME COLUMN priority TO old_priority;
ALTER TABLE job ADD COLUMN priority INTEGER NOT NULL DEFAULT 2 CHECK (priority IN (0, 1, 2, 3));
UPDATE job SET priority=old_priority WHERE old_priority<>2;
ALTER TABLE job DROP COLUMN old_priority;
CREATE INDEX job_queue ON job (priority, place) WHERE state = 'waiting';

-- Save the request before stopping the worker. A confirmed interruption is a restart, not a memory failure.
ALTER TABLE attempt ADD COLUMN cutoff_id TEXT REFERENCES job ON DELETE SET NULL CHECK (cutoff_id <> job_id);
CREATE INDEX attempt_cutoff ON attempt (cutoff_id,job_id) WHERE cutoff_id IS NOT NULL;
CREATE VIEW cutoff_holds AS
  SELECT a.job_id, a.cutoff_id FROM attempt a
  JOIN job j ON j.id=a.job_id JOIN job c ON c.id=a.cutoff_id
  WHERE a.cutoff_id IS NOT NULL AND j.ended_at IS NULL
    AND c.ended_at IS NULL AND c.latest=1 AND c.priority=0 AND c.paused_by IS NULL
    AND a.number=(SELECT max(number) FROM attempt WHERE job_id=a.job_id);

DROP TRIGGER job_state_order;
CREATE TRIGGER job_state_order BEFORE UPDATE OF state ON job
WHEN OLD.state <> NEW.state AND (
  OLD.state || ' ' || NEW.state NOT IN (
    'waiting running', 'waiting failed', 'waiting stopped', 'stopped waiting',
    'running stopping', 'running done', 'running failed', 'running stopped', 'running waiting',
    'stopping done', 'stopping failed', 'stopping stopped', 'stopping waiting')
  OR (OLD.state = 'stopped' AND EXISTS (SELECT 1 FROM attempt WHERE job_id = OLD.id))
  OR (OLD.state = 'stopping' AND NEW.state = 'waiting' AND NOT EXISTS (
        SELECT 1 FROM attempt WHERE job_id=OLD.id AND cutoff_id IS NOT NULL AND requeued_why='restart'
          AND number=(SELECT max(number) FROM attempt WHERE job_id=OLD.id)))
)
BEGIN
  SELECT RAISE(ABORT, 'a job cannot change to this state');
END;

PRAGMA user_version = 6;

-- Upgrade from version 6
-- Queue clock, also for samples from a helper. One time index for loading and expiring all computers.
CREATE TABLE memory_sample (
  at_ms       INTEGER NOT NULL,
  machine_id  TEXT NOT NULL REFERENCES machine,
  used_mb     INTEGER NOT NULL CHECK (used_mb BETWEEN 0 AND total_mb),
  total_mb    INTEGER NOT NULL CHECK (total_mb > 0),
  pressure    INTEGER NOT NULL CHECK (pressure BETWEEN 0 AND 3), -- normal, hold, freeze, stop
  PRIMARY KEY (at_ms, machine_id)
) STRICT, WITHOUT ROWID;

PRAGMA user_version = 7;

-- Upgrade from version 7
-- One ordered change per publication. A cursor from a different queue or a
-- discarded branch of a restored backup must never match by sequence alone.
CREATE TABLE watch_event (
  sequence INTEGER PRIMARY KEY,
  cursor   TEXT NOT NULL UNIQUE DEFAULT (lower(hex(randomblob(16)))),
  payload  TEXT NOT NULL CHECK (json_valid(payload))
) STRICT;

PRAGMA user_version = 8;

-- Upgrade from version 8
-- A project can use the same code on different computers, independent of local paths.
CREATE TABLE project_registry (
  id   INTEGER PRIMARY KEY,
  code TEXT NOT NULL UNIQUE CHECK (code <> '' AND code NOT GLOB '*[^A-Z]*'),
  name TEXT NOT NULL COLLATE NOCASE UNIQUE CHECK (trim(name) <> '')
) STRICT;

-- Allocation stays here even if files or all runs of an experiment are removed.
CREATE TABLE experiment (
  id               INTEGER PRIMARY KEY,
  project_id       INTEGER NOT NULL REFERENCES project_registry,
  round            INTEGER NOT NULL CHECK (round BETWEEN 1 AND 4294967295),
  task             INTEGER NOT NULL CHECK (task BETWEEN 1 AND 4294967295),
  parameter_set    INTEGER NOT NULL CHECK (parameter_set BETWEEN 1 AND 4294967295),
  task_key         TEXT CHECK (trim(task_key) <> ''),
  parameter_key    TEXT CHECK (trim(parameter_key) <> ''),
  input_signature  TEXT NOT NULL CHECK (input_signature <> ''), -- independent of machine and project path
  UNIQUE (project_id, round, task, parameter_set),
  UNIQUE (project_id, round, task, parameter_key)
) STRICT;
CREATE INDEX experiment_task_key ON experiment(project_id, round, task_key);
CREATE TRIGGER experiment_task_identity BEFORE INSERT ON experiment
WHEN EXISTS (SELECT 1 FROM experiment WHERE project_id=NEW.project_id AND round=NEW.round
                 AND task=NEW.task AND task_key IS NOT NEW.task_key)
  OR EXISTS (SELECT 1 FROM experiment WHERE project_id=NEW.project_id AND round=NEW.round
                 AND task_key=NEW.task_key AND task<>NEW.task)
BEGIN
  SELECT RAISE(ABORT, 'This task already has another number or key.');
END;

ALTER TABLE job ADD COLUMN experiment_id INTEGER REFERENCES experiment;
ALTER TABLE job ADD COLUMN experiment_link INTEGER NOT NULL DEFAULT 0
  CHECK (experiment_link IN (0,1) AND (experiment_link=0 OR experiment_id IS NOT NULL));
-- Edits and undo also change the reservation. Auto is a distinct request until scheduling.
ALTER TABLE job ADD COLUMN dedup_scope TEXT GENERATED ALWAYS AS (
  CASE WHEN experiment_id IS NULL OR experiment_link=1 THEN ''
       ELSE experiment_id || ':' || coalesce(asked_machine,'') END
) VIRTUAL;
CREATE INDEX job_experiment ON job(experiment_id) WHERE experiment_id IS NOT NULL;
DROP INDEX job_same_work;
CREATE UNIQUE INDEX job_same_work ON job(fingerprint)
  WHERE dedup_scope='' AND latest=1 AND state NOT IN ('failed','stopped');
CREATE UNIQUE INDEX job_numbered_scope ON job(dedup_scope)
  WHERE dedup_scope<>'' AND latest=1 AND state NOT IN ('failed','stopped');

ALTER TABLE machine ADD COLUMN code TEXT
  CHECK (code GLOB '[A-Z]*' AND code NOT GLOB '*[^A-Z0-9]*');
CREATE UNIQUE INDEX machine_code ON machine(code);
ALTER TABLE attempt ADD COLUMN machine_code TEXT;
CREATE INDEX attempt_code ON attempt(machine_code,machine_id) WHERE machine_code IS NOT NULL;
CREATE VIEW machine_prefix AS
  SELECT id, CASE WHEN system LIKE 'Windows%' THEN 'W' WHEN system LIKE 'mac%' THEN 'M'
                  WHEN system LIKE 'Linux%' THEN 'L' ELSE 'D' END AS prefix FROM machine;
-- Give the first existing computer of each system the short code. Retired computers sort last.
WITH numbered AS MATERIALIZED (
  SELECT id, prefix, row_number() OVER (PARTITION BY prefix ORDER BY removed_at IS NOT NULL,
      address IS NOT NULL, id) AS n FROM machine JOIN machine_prefix USING(id)
)
UPDATE machine SET code=(SELECT prefix || CASE WHEN n=1 THEN '' ELSE n END FROM numbered WHERE id=machine.id);

CREATE TRIGGER machine_assign_code AFTER INSERT ON machine WHEN NEW.code IS NULL
BEGIN
  UPDATE machine SET code=(
    WITH RECURSIVE candidate(n,prefix,value) AS (
      SELECT 1,prefix,prefix FROM machine_prefix WHERE id=NEW.id
      UNION ALL SELECT n+1,prefix,prefix || (n+1) FROM candidate
      WHERE EXISTS (SELECT 1 FROM machine WHERE code=value)
         OR EXISTS (SELECT 1 FROM attempt WHERE machine_code=value)
    )
    SELECT value FROM candidate ORDER BY n DESC LIMIT 1
  ) WHERE id=NEW.id;
END;

-- Keep the actual computer's code even when the owner changes it later.
CREATE TRIGGER attempt_assign_code AFTER INSERT ON attempt WHEN NEW.purpose='solve'
BEGIN
  UPDATE attempt SET machine_code=(SELECT code FROM machine WHERE id=NEW.machine_id) WHERE id=NEW.id;
END;

-- Waiting jobs can have ended attempts. An interrupted attempt belongs only to its own history row.
CREATE VIEW current_experiment AS
  SELECT j.id AS job_id,j.submission_id,p.code AS project_code,e.round,e.task,e.parameter_set,
         e.task_key,e.parameter_key,a.machine_code
  FROM job j JOIN experiment e ON e.id=j.experiment_id JOIN project_registry p ON p.id=e.project_id
  LEFT JOIN attempt a ON a.job_id=j.id
    AND a.number=(SELECT max(number) FROM attempt WHERE job_id=j.id AND purpose='solve')
    AND (a.ended_at IS NULL OR (j.ended_at IS NOT NULL AND a.cutoff_id IS NULL));

PRAGMA user_version = 9;

-- Upgrade from version 9
ALTER TABLE job ADD COLUMN python TEXT CHECK (
  python IS NULL OR (json_valid(python) AND json_type(python)='object')
); -- checked environment, packages, inputs and outputs. NULL for COMSOL.

-- User and kernel time at exit. An unobserved exit has no final reading.
ALTER TABLE attempt ADD COLUMN cpu_seconds REAL CHECK (cpu_seconds >= 0);

-- An accepted request can refer entirely to existing work, even across several submissions.
CREATE TABLE submission_receipt (
  root        TEXT NOT NULL,                           -- same ownership boundary as submission_source
  request_id  TEXT NOT NULL CHECK (length(CAST(request_id AS BLOB)) BETWEEN 1 AND 128),
  signature   TEXT NOT NULL CHECK (length(signature)=64),
  report      TEXT NOT NULL CHECK (json_valid(report) AND json_type(report)='object'),
  PRIMARY KEY (root, request_id)
) STRICT, WITHOUT ROWID;

PRAGMA user_version = 10;

-- Upgrade from version 10
-- Earlier attempts do not have a reliable initial booking. Never infer it from a later adjustment.
ALTER TABLE attempt ADD COLUMN initial_memory_mb INTEGER CHECK (initial_memory_mb > 0);
ALTER TABLE attempt ADD COLUMN commit_cap_mb INTEGER CHECK (commit_cap_mb > 0);
ALTER TABLE attempt ADD COLUMN commit_retry_mb INTEGER CHECK (commit_retry_mb > 0);
PRAGMA user_version = 11;

-- Upgrade from version 11
-- Replace the column whose old CHECK bound the booking budget to physical RAM.
ALTER TABLE machine ADD COLUMN budget_mb INTEGER NOT NULL DEFAULT 1024 CHECK (budget_mb BETWEEN 1 AND 4294967295);
UPDATE machine SET budget_mb=memory_limit_mb;
ALTER TABLE machine DROP COLUMN memory_limit_mb;
ALTER TABLE machine RENAME COLUMN budget_mb TO memory_limit_mb;
ALTER TABLE machine ADD COLUMN memory_hold_percent INTEGER NOT NULL DEFAULT 90 CHECK (memory_hold_percent BETWEEN 1 AND 98);
ALTER TABLE machine ADD COLUMN memory_freeze_percent INTEGER NOT NULL DEFAULT 95 CHECK (memory_freeze_percent BETWEEN 2 AND 99);
ALTER TABLE machine ADD COLUMN memory_stop_percent INTEGER NOT NULL DEFAULT 97 CHECK (memory_stop_percent BETWEEN 3 AND 100);
PRAGMA user_version = 12;

-- Upgrade from version 12
-- Copy the former queue preference once. New registrations use their own defaults.
ALTER TABLE machine ADD COLUMN recording_enabled INTEGER NOT NULL DEFAULT 1 CHECK (recording_enabled IN (0,1));
ALTER TABLE machine ADD COLUMN recording_interval INTEGER NOT NULL DEFAULT 5 CHECK (recording_interval IN (2,5,10));
UPDATE machine SET (recording_enabled,recording_interval) =
  (SELECT json_extract(value,'$.enabled'),json_extract(value,'$.interval') FROM setting WHERE name='recording')
  WHERE EXISTS (SELECT 1 FROM setting WHERE name='recording');
DELETE FROM setting WHERE name='recording';
PRAGMA user_version = 13;

-- Upgrade from version 13
ALTER TABLE job ADD COLUMN retry_limit INTEGER NOT NULL DEFAULT 1 CHECK (retry_limit BETWEEN 0 AND 4294967295);
ALTER TABLE attempt ADD COLUMN retry_error TEXT CHECK (retry_error IS NULL OR ended_at IS NOT NULL);
-- Earlier resource retries count toward the same job budget. Cutoff restarts do not.
UPDATE attempt SET retry_error=requeued_why
 WHERE purpose='solve' AND requeued_why IN ('out of memory','no room','GPU memory');
CREATE INDEX attempt_retry ON attempt(job_id,number) WHERE retry_error IS NOT NULL;
PRAGMA user_version = 14;
