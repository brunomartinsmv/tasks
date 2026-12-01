use std::path::{Path, PathBuf};

use directories::ProjectDirs;
use rusqlite::Connection;

use crate::error::{DomainError, DomainResult};

pub const CURRENT_SCHEMA_VERSION: u32 = 5;

pub fn default_db_path() -> DomainResult<PathBuf> {
    if let Ok(override_path) = std::env::var("TASKS_DB_PATH") {
        let trimmed = override_path.trim();
        if !trimmed.is_empty() {
            return Ok(PathBuf::from(trimmed));
        }
    }

    if let Some(dirs) = ProjectDirs::from("dev", "tasks", "tasks") {
        let dir = dirs.data_dir();
        std::fs::create_dir_all(dir)?;
        return Ok(dir.join("tasks.db"));
    }

    let fallback = std::env::current_dir()?.join("tasks.db");
    Ok(fallback)
}

pub fn open_connection(path: &Path) -> DomainResult<Connection> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)?;
    }

    let conn = Connection::open(path)?;
    configure_and_migrate(&conn)?;
    Ok(conn)
}

pub fn open_in_memory() -> DomainResult<Connection> {
    let conn = Connection::open_in_memory()?;
    configure_and_migrate(&conn)?;
    Ok(conn)
}

fn configure_and_migrate(conn: &Connection) -> DomainResult<()> {
    conn.execute_batch(
        "
        PRAGMA journal_mode = WAL;
        PRAGMA synchronous = NORMAL;
        PRAGMA foreign_keys = ON;
        PRAGMA busy_timeout = 5000;
        ",
    )?;

    // Fast-path check before taking an immediate write lock on every connection open.
    let initial_version: u32 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    if initial_version > CURRENT_SCHEMA_VERSION {
        return Err(DomainError::IncompatibleSchema {
            found: initial_version,
            supported: CURRENT_SCHEMA_VERSION,
        });
    }
    if initial_version == CURRENT_SCHEMA_VERSION {
        return Ok(());
    }

    // Serialize migrations across concurrent processes (`tasks-desktop` + `tasks-mcp`).
    conn.execute_batch("BEGIN IMMEDIATE;")?;
    let res = (|| -> DomainResult<()> {
        let user_version: u32 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        if user_version > CURRENT_SCHEMA_VERSION {
            return Err(DomainError::IncompatibleSchema {
                found: user_version,
                supported: CURRENT_SCHEMA_VERSION,
            });
        }
        if user_version < 2 {
            conn.execute_batch(SCHEMA_V2_SQL)?;
            conn.execute_batch("PRAGMA user_version = 2;")?;
        }
        if user_version < 3 {
            migrate_v2_to_v3(conn)?;
            conn.execute_batch("PRAGMA user_version = 3;")?;
        }
        if user_version < 4 {
            migrate_v3_to_v4(conn)?;
            conn.execute_batch("PRAGMA user_version = 4;")?;
        }
        if user_version < 5 {
            migrate_v4_to_v5(conn)?;
            conn.execute_batch("PRAGMA user_version = 5;")?;
        }
        Ok(())
    })();

    match res {
        Ok(()) => {
            conn.execute_batch("COMMIT;")?;
            Ok(())
        }
        Err(err) => {
            let _ = conn.execute_batch("ROLLBACK;");
            Err(err)
        }
    }
}

fn add_column_if_missing(
    conn: &Connection,
    table: &str,
    column: &str,
    col_def: &str,
) -> DomainResult<()> {
    let mut stmt = conn.prepare(&format!("PRAGMA table_info({table})"))?;
    let exists = stmt
        .query_map([], |r| r.get::<_, String>(1))?
        .filter_map(Result::ok)
        .any(|name| name == column);
    if !exists {
        conn.execute(
            &format!("ALTER TABLE {table} ADD COLUMN {column} {col_def}"),
            [],
        )?;
    }
    Ok(())
}

fn migrate_v2_to_v3(conn: &Connection) -> DomainResult<()> {
    add_column_if_missing(conn, "focus_sessions", "paused_at", "TEXT")?;
    add_column_if_missing(
        conn,
        "focus_sessions",
        "paused_seconds",
        "INTEGER NOT NULL DEFAULT 0",
    )?;
    add_column_if_missing(conn, "focus_sessions", "local_date", "TEXT")?;

    add_column_if_missing(conn, "checklist_items", "deleted_at", "TEXT")?;
    add_column_if_missing(conn, "habit_checkins", "deleted_at", "TEXT")?;

    add_column_if_missing(conn, "areas", "deleted_batch_id", "TEXT")?;
    add_column_if_missing(conn, "projects", "deleted_batch_id", "TEXT")?;
    add_column_if_missing(conn, "sections", "deleted_batch_id", "TEXT")?;
    add_column_if_missing(conn, "tasks", "deleted_batch_id", "TEXT")?;
    add_column_if_missing(conn, "habits", "deleted_batch_id", "TEXT")?;
    add_column_if_missing(conn, "countdowns", "deleted_batch_id", "TEXT")?;

    conn.execute(
        "UPDATE meta SET value = '3' WHERE key = 'schema_version'",
        [],
    )?;
    Ok(())
}

fn migrate_v3_to_v4(conn: &Connection) -> DomainResult<()> {
    // Tracks the next recurring occurrence spawned on completion so `complete -> reopen -> complete` never duplicates it.
    add_column_if_missing(conn, "tasks", "spawned_next_id", "TEXT")?;
    conn.execute(
        "UPDATE meta SET value = '4' WHERE key = 'schema_version'",
        [],
    )?;
    Ok(())
}

fn migrate_v4_to_v5(conn: &Connection) -> DomainResult<()> {
    // Project schedule state (`anytime` vs `someday`) and project tags per CONTEXT.md domain model.
    add_column_if_missing(
        conn,
        "projects",
        "schedule_state",
        "TEXT NOT NULL DEFAULT 'anytime'",
    )?;
    conn.execute_batch(
        "
        CREATE TABLE IF NOT EXISTS project_tags (
            project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
            tag_id TEXT NOT NULL REFERENCES tags(id) ON DELETE CASCADE,
            PRIMARY KEY (project_id, tag_id)
        );
        CREATE INDEX IF NOT EXISTS idx_project_tags_tag ON project_tags(tag_id);
        ",
    )?;

    // Backfill `spawned_next_id` on pre-v4 completed recurring tasks when a single unambiguous successor exists.
    conn.execute(
        "UPDATE tasks
         SET spawned_next_id = (
             SELECT succ.id
             FROM tasks AS succ
             WHERE succ.id != tasks.id
               AND succ.title = tasks.title
               AND succ.recurrence_json = tasks.recurrence_json
               AND COALESCE(succ.project_id, '') = COALESCE(tasks.project_id, '')
               AND COALESCE(succ.area_id, '') = COALESCE(tasks.area_id, '')
               AND succ.created_at >= COALESCE(tasks.completed_at, tasks.updated_at)
             ORDER BY succ.created_at ASC
             LIMIT 1
         )
         WHERE status = 'completed'
           AND recurrence_json IS NOT NULL
           AND spawned_next_id IS NULL",
        [],
    )?;

    conn.execute(
        "UPDATE meta SET value = '5' WHERE key = 'schema_version'",
        [],
    )?;
    Ok(())
}

const SCHEMA_V2_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS meta (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL
);

INSERT OR IGNORE INTO meta (key, value) VALUES ('schema_version', '2');
INSERT OR IGNORE INTO meta (key, value) VALUES ('revision', '0');
INSERT OR IGNORE INTO meta (key, value) VALUES ('focus_work_minutes', '25');
INSERT OR IGNORE INTO meta (key, value) VALUES ('focus_short_break_minutes', '5');
INSERT OR IGNORE INTO meta (key, value) VALUES ('focus_long_break_minutes', '15');
INSERT OR IGNORE INTO meta (key, value) VALUES ('focus_cycles_before_long_break', '4');

CREATE TABLE IF NOT EXISTS areas (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    position INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    deleted_at TEXT
);

CREATE TABLE IF NOT EXISTS projects (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    notes TEXT NOT NULL DEFAULT '',
    area_id TEXT REFERENCES areas(id) ON DELETE SET NULL,
    parent_project_id TEXT REFERENCES projects(id) ON DELETE SET NULL,
    deadline TEXT,
    status TEXT NOT NULL DEFAULT 'active',
    position INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    completed_at TEXT,
    deleted_at TEXT,
    CHECK (NOT (area_id IS NOT NULL AND parent_project_id IS NOT NULL))
);

CREATE TABLE IF NOT EXISTS sections (
    id TEXT PRIMARY KEY,
    project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    position INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    deleted_at TEXT
);

CREATE TABLE IF NOT EXISTS tags (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL UNIQUE COLLATE NOCASE,
    color TEXT
);

CREATE TABLE IF NOT EXISTS tasks (
    id TEXT PRIMARY KEY,
    title TEXT NOT NULL,
    notes TEXT NOT NULL DEFAULT '',
    status TEXT NOT NULL DEFAULT 'open',
    priority TEXT NOT NULL DEFAULT 'p4',
    schedule_state TEXT NOT NULL DEFAULT 'inbox',
    planned_date TEXT,
    time_block_start INTEGER,
    time_block_duration INTEGER,
    deadline TEXT,
    recurrence_json TEXT,
    area_id TEXT REFERENCES areas(id) ON DELETE SET NULL,
    project_id TEXT REFERENCES projects(id) ON DELETE SET NULL,
    section_id TEXT REFERENCES sections(id) ON DELETE SET NULL,
    position INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    completed_at TEXT,
    deleted_at TEXT
);

CREATE TABLE IF NOT EXISTS task_tags (
    task_id TEXT NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
    tag_id TEXT NOT NULL REFERENCES tags(id) ON DELETE CASCADE,
    PRIMARY KEY (task_id, tag_id)
);

CREATE TABLE IF NOT EXISTS checklist_items (
    id TEXT PRIMARY KEY,
    task_id TEXT NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
    title TEXT NOT NULL,
    completed INTEGER NOT NULL DEFAULT 0,
    position INTEGER NOT NULL DEFAULT 0
);

CREATE INDEX IF NOT EXISTS idx_tasks_deleted_status ON tasks(deleted_at, status);
CREATE INDEX IF NOT EXISTS idx_tasks_schedule ON tasks(schedule_state, planned_date);
CREATE INDEX IF NOT EXISTS idx_tasks_deadline ON tasks(deadline);
CREATE INDEX IF NOT EXISTS idx_tasks_project ON tasks(project_id, section_id);
CREATE INDEX IF NOT EXISTS idx_tasks_priority ON tasks(priority);
CREATE INDEX IF NOT EXISTS idx_projects_parent ON projects(parent_project_id);
CREATE INDEX IF NOT EXISTS idx_projects_area ON projects(area_id);
CREATE INDEX IF NOT EXISTS idx_checklist_task ON checklist_items(task_id, position);

CREATE TABLE IF NOT EXISTS habits (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    notes TEXT NOT NULL DEFAULT '',
    area_id TEXT REFERENCES areas(id) ON DELETE SET NULL,
    frequency_json TEXT NOT NULL,
    goal_json TEXT NOT NULL,
    archived INTEGER NOT NULL DEFAULT 0,
    position INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    deleted_at TEXT
);

CREATE TABLE IF NOT EXISTS habit_checkins (
    id TEXT PRIMARY KEY,
    habit_id TEXT NOT NULL REFERENCES habits(id) ON DELETE CASCADE,
    date TEXT NOT NULL,
    status TEXT NOT NULL,
    value REAL NOT NULL DEFAULT 0.0,
    notes TEXT NOT NULL DEFAULT '',
    updated_at TEXT NOT NULL,
    UNIQUE (habit_id, date)
);

CREATE TABLE IF NOT EXISTS focus_sessions (
    id TEXT PRIMARY KEY,
    mode TEXT NOT NULL,
    status TEXT NOT NULL,
    planned_seconds INTEGER,
    elapsed_seconds INTEGER NOT NULL DEFAULT 0,
    started_at TEXT NOT NULL,
    ended_at TEXT,
    task_id TEXT REFERENCES tasks(id) ON DELETE SET NULL,
    habit_id TEXT REFERENCES habits(id) ON DELETE SET NULL,
    notes TEXT NOT NULL DEFAULT '',
    CHECK (NOT (task_id IS NOT NULL AND habit_id IS NOT NULL))
);

CREATE TABLE IF NOT EXISTS countdowns (
    id TEXT PRIMARY KEY,
    title TEXT NOT NULL,
    notes TEXT NOT NULL DEFAULT '',
    target_date TEXT NOT NULL,
    direction TEXT NOT NULL DEFAULT 'down',
    repeat_yearly INTEGER NOT NULL DEFAULT 0,
    pinned INTEGER NOT NULL DEFAULT 0,
    project_id TEXT REFERENCES projects(id) ON DELETE SET NULL,
    task_id TEXT REFERENCES tasks(id) ON DELETE SET NULL,
    position INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    deleted_at TEXT,
    CHECK (NOT (project_id IS NOT NULL AND task_id IS NOT NULL))
);

CREATE INDEX IF NOT EXISTS idx_habits_deleted ON habits(deleted_at, archived);
CREATE INDEX IF NOT EXISTS idx_habit_checkins_habit_date ON habit_checkins(habit_id, date);
CREATE INDEX IF NOT EXISTS idx_focus_sessions_started ON focus_sessions(started_at DESC);
CREATE INDEX IF NOT EXISTS idx_focus_sessions_status ON focus_sessions(status);
CREATE INDEX IF NOT EXISTS idx_countdowns_deleted ON countdowns(deleted_at, pinned);
"#;
