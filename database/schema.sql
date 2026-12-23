-- COMSOL runner, database of the engine. SQLite 3.37 or later. See README.md in this folder.
-- Times are milliseconds since 1970 in UTC. Sizes are MB unless the name says otherwise.
-- Yes/no columns hold 1 or 0.

PRAGMA user_version = 1;

-- One row per computer. What it has is read from its system whenever the engine starts or connects. The
-- address, the two folders and how much COMSOL may use are set by the owner.
CREATE TABLE machine (
  id              TEXT PRIMARY KEY,                     -- 'win', 'mac', 'lab-pc'; stays the same when it is renamed
  name            TEXT NOT NULL UNIQUE,
  address         TEXT CHECK (address <> ''),           -- what stands after `ssh`; NULL: this computer
  comsol_path     TEXT NOT NULL,                        -- where COMSOL is installed
  job_folder      TEXT NOT NULL,                        -- where its jobs run
  system          TEXT NOT NULL,                        -- 'Windows 11'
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

-- One COMSOL run in the queue: what was asked for, and how it ended.
CREATE TABLE job (
  id              TEXT PRIMARY KEY,                     -- 'J141', or 'J142.4' for run 4 of a batch
  submission_id   INTEGER NOT NULL REFERENCES submission ON DELETE CASCADE,
  run             INTEGER NOT NULL CHECK (run >= 0),    -- 0 for a single job
  name            TEXT NOT NULL,
  script          TEXT NOT NULL,                        -- RingSweep.java, or plate.mph; the runs of a batch can have different ones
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
  request_mb     INTEGER CHECK (request_mb > 0),        -- what its solver asked for; NULL: not seen, as on the Mac
  first_solve_mb INTEGER CHECK (first_solve_mb > 0),    -- most reserved when its first solve was over, on the Mac most RAM; NULL: not over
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

-- A late message must not bring an ended job back. Only a job that never started can return.
CREATE TRIGGER job_state_order BEFORE UPDATE OF state ON job
WHEN OLD.state <> NEW.state AND (
  OLD.state || ' ' || NEW.state NOT IN (
    'waiting running', 'waiting stopped', 'stopped waiting',
    'running stopping', 'running done', 'running failed', 'running stopped', 'running waiting',
    'stopping done', 'stopping failed', 'stopping stopped')
  OR (OLD.state = 'stopped' AND EXISTS (SELECT 1 FROM attempt WHERE job_id = OLD.id))
)
BEGIN
  SELECT RAISE(ABORT, 'a job cannot change to this state');
END;

-- A folder can be cleaned only when all its jobs have ended.
CREATE TRIGGER file_in_use BEFORE UPDATE OF state ON file
WHEN NEW.state = 'deleted' AND EXISTS (SELECT 1 FROM job WHERE submission_id = NEW.submission_id AND ended_at IS NULL)
BEGIN
  SELECT RAISE(ABORT, 'a job of this folder has not ended');
END;
