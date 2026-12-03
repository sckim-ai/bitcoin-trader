CREATE TABLE IF NOT EXISTS walkforward_runs (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    created_at TEXT DEFAULT CURRENT_TIMESTAMP,
    status TEXT NOT NULL,
    config_json TEXT NOT NULL,
    finished_at TEXT
);

CREATE TABLE IF NOT EXISTS walkforward_folds (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    run_id INTEGER NOT NULL REFERENCES walkforward_runs(id) ON DELETE CASCADE,
    strategy_key TEXT NOT NULL,
    repeat INTEGER NOT NULL,
    fold_index INTEGER NOT NULL,
    test_start TEXT NOT NULL,
    test_end TEXT NOT NULL,
    ret REAL NOT NULL,
    bh REAL NOT NULL,
    trades INTEGER NOT NULL,
    wins INTEGER NOT NULL,
    max_dd REAL NOT NULL,
    params_json TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_wf_folds_run ON walkforward_folds(run_id, strategy_key, repeat);
