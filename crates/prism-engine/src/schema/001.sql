CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL) WITHOUT ROWID;

CREATE TABLE credentials (
  id INTEGER PRIMARY KEY,
  name TEXT NOT NULL UNIQUE COLLATE NOCASE,
  username TEXT NOT NULL,
  kind TEXT NOT NULL,
  has_enable INTEGER NOT NULL DEFAULT 0,
  sealed BLOB NOT NULL,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL
);

CREATE TABLE sources (
  id INTEGER PRIMARY KEY,
  name TEXT NOT NULL UNIQUE COLLATE NOCASE,
  kind TEXT NOT NULL,
  url TEXT NOT NULL DEFAULT '',
  tls TEXT NOT NULL DEFAULT '{"kind":"system"}',
  api_credential INTEGER REFERENCES credentials(id) ON DELETE SET NULL,
  cli_credential INTEGER REFERENCES credentials(id) ON DELETE SET NULL,
  lab INTEGER NOT NULL DEFAULT 0,
  last_sync TEXT,
  last_error TEXT,
  created_at TEXT NOT NULL
);

CREATE TABLE devices (
  id INTEGER PRIMARY KEY,
  source_id INTEGER NOT NULL REFERENCES sources(id) ON DELETE CASCADE,
  external_id TEXT NOT NULL,
  hostname TEXT NOT NULL,
  address TEXT NOT NULL,
  site TEXT NOT NULL DEFAULT '',
  role TEXT NOT NULL DEFAULT '',
  os TEXT NOT NULL DEFAULT 'unknown',
  model TEXT,
  version TEXT,
  serial TEXT,
  tags TEXT NOT NULL DEFAULT '[]',
  notes TEXT NOT NULL DEFAULT '',
  -- Where to connect when it is not address:22 (NAT, jump hosts, the lab).
  connect_host TEXT,
  connect_port INTEGER,
  credential_id INTEGER REFERENCES credentials(id) ON DELETE SET NULL,
  algorithms TEXT,
  reachability TEXT,
  lab INTEGER NOT NULL DEFAULT 0,
  security TEXT,
  last_error TEXT,
  last_attempt TEXT,
  missing_since TEXT,
  created_at TEXT NOT NULL,
  UNIQUE (source_id, external_id)
);

-- Latest snapshot of each device, plus one per day for trends.
CREATE TABLE snapshots (
  id INTEGER PRIMARY KEY,
  device_id INTEGER NOT NULL REFERENCES devices(id) ON DELETE CASCADE,
  collected_at TEXT NOT NULL,
  day TEXT NOT NULL,
  body BLOB NOT NULL,
  config_id INTEGER,
  UNIQUE (device_id, day)
);

-- Running configurations. Encrypted, because they contain secrets.
CREATE TABLE configs (
  id INTEGER PRIMARY KEY,
  device_id INTEGER NOT NULL REFERENCES devices(id) ON DELETE CASCADE,
  fingerprint TEXT NOT NULL,
  first_seen TEXT NOT NULL,
  last_seen TEXT NOT NULL,
  lines INTEGER NOT NULL,
  added INTEGER NOT NULL DEFAULT 0,
  removed INTEGER NOT NULL DEFAULT 0,
  plan INTEGER,
  sealed BLOB NOT NULL
);
CREATE INDEX configs_device ON configs(device_id, id DESC);

-- What PRISM itself has seen on a port, so idle time survives a reload.
CREATE TABLE sightings (
  device_id INTEGER NOT NULL REFERENCES devices(id) ON DELETE CASCADE,
  port TEXT NOT NULL,
  seen TEXT NOT NULL,
  PRIMARY KEY (device_id, port)
) WITHOUT ROWID;

CREATE TABLE findings (
  device_id INTEGER NOT NULL REFERENCES devices(id) ON DELETE CASCADE,
  rule TEXT NOT NULL,
  first_seen TEXT NOT NULL,
  PRIMARY KEY (device_id, rule)
) WITHOUT ROWID;

CREATE TABLE exceptions (
  id INTEGER PRIMARY KEY,
  rule TEXT NOT NULL,
  device_id INTEGER REFERENCES devices(id) ON DELETE CASCADE,
  port TEXT,
  reason TEXT NOT NULL,
  created_by TEXT NOT NULL,
  created_at TEXT NOT NULL,
  expires_at TEXT NOT NULL
);

-- Custom packs, and changes made to built-in ones.
CREATE TABLE packs (id TEXT PRIMARY KEY, body TEXT NOT NULL, updated_at TEXT NOT NULL) WITHOUT ROWID;

CREATE TABLE metrics (
  day TEXT NOT NULL,
  scope TEXT NOT NULL,
  name TEXT NOT NULL,
  value REAL NOT NULL,
  simulated INTEGER NOT NULL DEFAULT 0,
  PRIMARY KEY (scope, name, day)
) WITHOUT ROWID;

CREATE TABLE host_keys (
  endpoint TEXT PRIMARY KEY,
  algorithm TEXT NOT NULL,
  fingerprint TEXT NOT NULL,
  first_seen TEXT NOT NULL,
  approved_by TEXT
) WITHOUT ROWID;

CREATE TABLE jobs (
  id INTEGER PRIMARY KEY,
  state TEXT NOT NULL,
  body TEXT NOT NULL
);

CREATE TABLE schedules (
  id INTEGER PRIMARY KEY,
  name TEXT NOT NULL UNIQUE COLLATE NOCASE,
  body TEXT NOT NULL,
  enabled INTEGER NOT NULL DEFAULT 1,
  next_run TEXT,
  last_run TEXT,
  last_job INTEGER
);

CREATE TABLE plans (
  id INTEGER PRIMARY KEY,
  state TEXT NOT NULL,
  -- For lists: title, size and risk. Never commands.
  summary TEXT NOT NULL,
  -- Approval, progress and outcome.
  status TEXT NOT NULL,
  -- Commands can contain secrets, so the body is encrypted. It never changes.
  sealed BLOB NOT NULL
);

-- What happened on each device while a plan ran.
CREATE TABLE plan_runs (
  plan_id INTEGER NOT NULL REFERENCES plans(id) ON DELETE CASCADE,
  device_id INTEGER NOT NULL,
  state TEXT NOT NULL,
  body TEXT NOT NULL,
  PRIMARY KEY (plan_id, device_id)
) WITHOUT ROWID;

CREATE TABLE approvers (
  id INTEGER PRIMARY KEY,
  name TEXT NOT NULL UNIQUE COLLATE NOCASE,
  public_key TEXT NOT NULL,
  kdf TEXT NOT NULL,
  sealed_key BLOB NOT NULL,
  created_at TEXT NOT NULL,
  revoked_at TEXT
);

CREATE TABLE audit (
  seq INTEGER PRIMARY KEY,
  at TEXT NOT NULL,
  actor TEXT NOT NULL,
  action TEXT NOT NULL,
  subject TEXT NOT NULL,
  detail TEXT NOT NULL,
  prev TEXT NOT NULL,
  hash TEXT NOT NULL,
  signature TEXT
);
CREATE TRIGGER audit_no_update BEFORE UPDATE ON audit BEGIN SELECT RAISE(ABORT, 'the audit log is append-only'); END;
CREATE TRIGGER audit_no_delete BEFORE DELETE ON audit BEGIN SELECT RAISE(ABORT, 'the audit log is append-only'); END;

CREATE TABLE views (
  id INTEGER PRIMARY KEY,
  name TEXT NOT NULL,
  page TEXT NOT NULL,
  body TEXT NOT NULL,
  UNIQUE (page, name)
);

CREATE TABLE snippets (
  id INTEGER PRIMARY KEY,
  name TEXT NOT NULL,
  category TEXT NOT NULL,
  command TEXT NOT NULL,
  description TEXT NOT NULL DEFAULT '',
  favorite INTEGER NOT NULL DEFAULT 0,
  builtin INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE session_logs (
  id INTEGER PRIMARY KEY,
  title TEXT NOT NULL,
  device_id INTEGER REFERENCES devices(id) ON DELETE SET NULL,
  started_at TEXT NOT NULL,
  finished_at TEXT,
  bytes INTEGER NOT NULL DEFAULT 0,
  sealed BLOB
);
