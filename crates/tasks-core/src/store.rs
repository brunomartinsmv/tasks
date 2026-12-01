use std::collections::HashMap;
use std::path::Path;

use chrono::{DateTime, Duration, NaiveDate, Utc};
use rusqlite::{Connection, OptionalExtension, Row, params};
use uuid::Uuid;

use crate::db;
use crate::error::{DomainError, DomainResult};
use crate::model::{
    Area, CheckinStatus, ChecklistItem, CompleteTaskResult, CreateProjectInput, CreateTaskInput,
    EisenhowerMatrix, Priority, Project, ProjectStatus, RecurrenceRule, ScheduleState, Section,
    SidebarCounts, StructureSummary, Tag, Task, TaskStatus, TimeBlock, TodayView, TrashBundle,
    UpdateProjectInput, UpdateTaskInput,
};
use crate::recurrence::next_occurrence_date;

const ACTIVE_CONTAINER_FILTER: &str = "
  AND (project_id IS NULL OR project_id IN (SELECT id FROM projects WHERE deleted_at IS NULL))
  AND (area_id IS NULL OR area_id IN (SELECT id FROM areas WHERE deleted_at IS NULL))
";

pub struct TaskStore {
    pub(crate) conn: Connection,
}

impl TaskStore {
    pub fn open(path: &Path) -> DomainResult<Self> {
        let conn = db::open_connection(path)?;
        Ok(Self { conn })
    }

    pub fn open_default() -> DomainResult<Self> {
        let path = db::default_db_path()?;
        Self::open(&path)
    }

    pub fn open_in_memory() -> DomainResult<Self> {
        let conn = db::open_in_memory()?;
        Ok(Self { conn })
    }

    /// Executes `f` inside an atomic SQLite `BEGIN IMMEDIATE` transaction (or `SAVEPOINT` if nested).
    pub(crate) fn with_immediate_tx<T, F>(&self, f: F) -> DomainResult<T>
    where
        F: FnOnce() -> DomainResult<T>,
    {
        if !self.conn.is_autocommit() {
            let sp = format!("sp_{}", Uuid::new_v4().simple());
            self.conn.execute_batch(&format!("SAVEPOINT {sp};"))?;
            match f() {
                Ok(val) => {
                    self.conn.execute_batch(&format!("RELEASE SAVEPOINT {sp};"))?;
                    Ok(val)
                }
                Err(err) => {
                    let _ = self
                        .conn
                        .execute_batch(&format!("ROLLBACK TO SAVEPOINT {sp}; RELEASE SAVEPOINT {sp};"));
                    Err(err)
                }
            }
        } else {
            self.conn.execute_batch("BEGIN IMMEDIATE;")?;
            match f() {
                Ok(val) => {
                    self.conn.execute_batch("COMMIT;")?;
                    Ok(val)
                }
                Err(err) => {
                    let _ = self.conn.execute_batch("ROLLBACK;");
                    Err(err)
                }
            }
        }
    }

    /// Detects writes performed by external processes (such as `tasks-mcp`) over SQLite WAL.
    pub fn db_revision(&self) -> DomainResult<(i64, i64)> {
        let data_version: i64 =
            self.conn
                .query_row("PRAGMA data_version", [], |row| row.get(0))?;
        let app_rev: i64 = self
            .conn
            .query_row(
                "SELECT CAST(value AS INTEGER) FROM meta WHERE key = 'revision'",
                [],
                |row| row.get(0),
            )
            .optional()?
            .unwrap_or(0);
        Ok((data_version, app_rev))
    }

    pub(crate) fn bump_revision(&self) -> DomainResult<()> {
        self.conn.execute(
            "UPDATE meta SET value = CAST(CAST(value AS INTEGER) + 1 AS TEXT) WHERE key = 'revision'",
            [],
        )?;
        Ok(())
    }

    // -------------------------------------------------------------------------
    // Areas
    // -------------------------------------------------------------------------

    pub fn create_area(&self, name: &str) -> DomainResult<Area> {
        let name = name.trim();
        if name.is_empty() {
            return Err(DomainError::InvalidInput(
                "Nome da Área não pode ser vazio".into(),
            ));
        }

        let id = Uuid::new_v4().to_string();
        let now = Utc::now();

        self.with_immediate_tx(|| {
            let position = self.next_position("areas")?;
            self.conn.execute(
                "INSERT INTO areas (id, name, position, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5)",
                params![id, name, position, now.to_rfc3339(), now.to_rfc3339()],
            )?;
            self.bump_revision()?;
            Ok(())
        })?;
        self.get_area(&id)
    }

    pub fn rename_area(&self, id: &str, name: &str) -> DomainResult<Area> {
        let name = name.trim();
        if name.is_empty() {
            return Err(DomainError::InvalidInput(
                "Nome da Área não pode ser vazio".into(),
            ));
        }
        self.with_immediate_tx(|| {
            let now = Utc::now().to_rfc3339();
            let changed = self.conn.execute(
                "UPDATE areas SET name = ?1, updated_at = ?2 WHERE id = ?3 AND deleted_at IS NULL",
                params![name, now, id],
            )?;
            if changed == 0 {
                return Err(DomainError::NotFound(format!("Área {id}")));
            }
            self.bump_revision()?;
            Ok(())
        })?;
        self.get_area(id)
    }

    /// Cascades soft-delete with a shared `deleted_batch_id` to child Projects, Subprojects, Tasks and Habits.
    pub fn soft_delete_area(&self, id: &str) -> DomainResult<()> {
        self.with_immediate_tx(|| {
            let now = Utc::now().to_rfc3339();
            let batch_id = Uuid::new_v4().to_string();
            let changed = self.conn.execute(
                "UPDATE areas SET deleted_at = ?1, deleted_batch_id = ?2, updated_at = ?1
                 WHERE id = ?3 AND deleted_at IS NULL",
                params![now, batch_id, id],
            )?;
            if changed == 0 {
                return Err(DomainError::NotFound(format!("Área {id}")));
            }

            // Cascade to top-level projects in this area
            self.conn.execute(
                "UPDATE projects SET deleted_at = ?1, deleted_batch_id = ?2, updated_at = ?1
                 WHERE area_id = ?3 AND deleted_at IS NULL",
                params![now, batch_id, id],
            )?;
            // Cascade to child projects of those projects
            self.conn.execute(
                "UPDATE projects SET deleted_at = ?1, deleted_batch_id = ?2, updated_at = ?1
                 WHERE parent_project_id IN (SELECT id FROM projects WHERE area_id = ?3)
                   AND deleted_at IS NULL",
                params![now, batch_id, id],
            )?;
            // Cascade to sections in affected projects
            self.conn.execute(
                "UPDATE sections SET deleted_at = ?1, deleted_batch_id = ?2, updated_at = ?1
                 WHERE project_id IN (
                     SELECT id FROM projects WHERE area_id = ?3
                     UNION
                     SELECT id FROM projects WHERE parent_project_id IN (SELECT id FROM projects WHERE area_id = ?3)
                 ) AND deleted_at IS NULL",
                params![now, batch_id, id],
            )?;
            // Cascade to tasks in this area or its projects/subprojects
            self.conn.execute(
                "UPDATE tasks SET deleted_at = ?1, deleted_batch_id = ?2, updated_at = ?1
                 WHERE deleted_at IS NULL AND (
                     area_id = ?3
                     OR project_id IN (SELECT id FROM projects WHERE area_id = ?3)
                     OR project_id IN (
                         SELECT id FROM projects WHERE parent_project_id IN (SELECT id FROM projects WHERE area_id = ?3)
                     )
                 )",
                params![now, batch_id, id],
            )?;
            // Cascade to habits directly inside this area
            self.conn.execute(
                "UPDATE habits SET deleted_at = ?1, deleted_batch_id = ?2, updated_at = ?1
                 WHERE area_id = ?3 AND deleted_at IS NULL",
                params![now, batch_id, id],
            )?;

            self.bump_revision()?;
            Ok(())
        })
    }

    pub fn restore_area(&self, id: &str) -> DomainResult<Area> {
        self.with_immediate_tx(|| {
            let batch_id: Option<String> = self
                .conn
                .query_row(
                    "SELECT deleted_batch_id FROM areas WHERE id = ?1",
                    params![id],
                    |r| r.get(0),
                )
                .optional()?
                .ok_or_else(|| DomainError::NotFound(format!("Área {id}")))?;

            let now = Utc::now().to_rfc3339();
            self.conn.execute(
                "UPDATE areas SET deleted_at = NULL, deleted_batch_id = NULL, updated_at = ?1 WHERE id = ?2",
                params![now, id],
            )?;

            if let Some(bid) = batch_id {
                for table in ["projects", "sections", "tasks", "habits"] {
                    self.conn.execute(
                        &format!(
                            "UPDATE {table} SET deleted_at = NULL, deleted_batch_id = NULL, updated_at = ?1
                             WHERE deleted_batch_id = ?2"
                        ),
                        params![now, bid],
                    )?;
                }
            }
            self.bump_revision()?;
            Ok(())
        })?;
        self.get_area(id)
    }

    pub fn purge_area(&self, id: &str) -> DomainResult<()> {
        self.with_immediate_tx(|| {
            self.conn
                .execute("DELETE FROM areas WHERE id = ?1", params![id])?;
            self.bump_revision()?;
            Ok(())
        })
    }

    pub fn get_area(&self, id: &str) -> DomainResult<Area> {
        self.conn
            .query_row(
                "SELECT id, name, position, created_at, updated_at, deleted_at FROM areas WHERE id = ?1",
                params![id],
                row_to_area,
            )
            .optional()?
            .ok_or_else(|| DomainError::NotFound(format!("Área {id}")))
    }

    pub fn list_areas(&self) -> DomainResult<Vec<Area>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, name, position, created_at, updated_at, deleted_at
             FROM areas WHERE deleted_at IS NULL ORDER BY position ASC, created_at ASC",
        )?;
        let rows = stmt
            .query_map([], row_to_area)?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    // -------------------------------------------------------------------------
    // Projects (enforces max 1 level of subproject across active + trash!)
    // -------------------------------------------------------------------------

    pub fn create_project(&self, input: CreateProjectInput) -> DomainResult<Project> {
        let name = input.name.trim();
        if name.is_empty() {
            return Err(DomainError::InvalidInput(
                "Nome do Projeto não pode ser vazio".into(),
            ));
        }

        let id = Uuid::new_v4().to_string();
        let now = Utc::now();

        self.with_immediate_tx(|| {
            let (area_id, parent_project_id) =
                self.validate_project_parent(None, input.area_id, input.parent_project_id)?;
            let position = self.next_position("projects")?;
            self.conn.execute(
                "INSERT INTO projects (id, name, notes, area_id, parent_project_id, deadline, status, position, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'active', ?7, ?8, ?9)",
                params![
                    id,
                    name,
                    input.notes,
                    area_id,
                    parent_project_id,
                    input.deadline.map(|d| d.format("%Y-%m-%d").to_string()),
                    position,
                    now.to_rfc3339(),
                    now.to_rfc3339(),
                ],
            )?;
            self.bump_revision()?;
            Ok(())
        })?;
        self.get_project(&id)
    }

    pub fn update_project(&self, id: &str, input: UpdateProjectInput) -> DomainResult<Project> {
        self.with_immediate_tx(|| {
            let existing = self.get_project(id)?;
            let name = match input.name {
                Some(n) => {
                    let t = n.trim().to_string();
                    if t.is_empty() {
                        return Err(DomainError::InvalidInput(
                            "Nome do Projeto não pode ser vazio".into(),
                        ));
                    }
                    t
                }
                None => existing.name,
            };
            let notes = input.notes.unwrap_or(existing.notes);
            let deadline = match input.deadline {
                Some(d) => d,
                None => existing.deadline,
            };

            let area_changed = input.area_id.is_some();
            let parent_changed = input.parent_project_id.is_some();
            let next_area = match input.area_id {
                Some(a) => a,
                None => existing.area_id.clone(),
            };
            let next_parent = match input.parent_project_id {
                Some(p) => p,
                None => existing.parent_project_id.clone(),
            };

            let (area_id, parent_project_id) = if area_changed || parent_changed {
                self.validate_project_parent(Some(id), next_area, next_parent)?
            } else {
                (existing.area_id, existing.parent_project_id)
            };

            let now = Utc::now();
            self.conn.execute(
                "UPDATE projects
                 SET name = ?1, notes = ?2, area_id = ?3, parent_project_id = ?4, deadline = ?5, updated_at = ?6
                 WHERE id = ?7",
                params![
                    name,
                    notes,
                    area_id,
                    parent_project_id,
                    deadline.map(|d| d.format("%Y-%m-%d").to_string()),
                    now.to_rfc3339(),
                    id,
                ],
            )?;
            self.bump_revision()?;
            Ok(())
        })?;
        self.get_project(id)
    }

    pub fn complete_project(&self, id: &str, complete_children: bool) -> DomainResult<Project> {
        self.with_immediate_tx(|| {
            let proj = self.get_project(id)?;
            if proj.deleted_at.is_some() {
                return Err(DomainError::NotFound(format!("Projeto {id}")));
            }
            let now = Utc::now().to_rfc3339();
            let changed = self.conn.execute(
                "UPDATE projects SET status = 'completed', completed_at = ?1, updated_at = ?1
                 WHERE id = ?2 AND status = 'active' AND deleted_at IS NULL",
                params![now, id],
            )?;

            if changed == 1 && complete_children {
                self.conn.execute(
                    "UPDATE projects SET status = 'completed', completed_at = ?1, updated_at = ?1
                     WHERE parent_project_id = ?2 AND deleted_at IS NULL AND status = 'active'",
                    params![now, id],
                )?;
                self.conn.execute(
                    "UPDATE tasks SET status = 'completed', completed_at = ?1, updated_at = ?1
                     WHERE deleted_at IS NULL AND status = 'open'
                     AND (project_id = ?2 OR project_id IN (SELECT id FROM projects WHERE parent_project_id = ?2))",
                    params![now, id],
                )?;
            }

            if changed == 1 {
                self.bump_revision()?;
            }
            Ok(())
        })?;
        self.get_project(id)
    }

    pub fn reopen_project(&self, id: &str) -> DomainResult<Project> {
        self.with_immediate_tx(|| {
            let now = Utc::now().to_rfc3339();
            let changed = self.conn.execute(
                "UPDATE projects SET status = 'active', completed_at = NULL, updated_at = ?1 WHERE id = ?2",
                params![now, id],
            )?;
            if changed == 0 {
                return Err(DomainError::NotFound(format!("Projeto {id}")));
            }
            self.bump_revision()?;
            Ok(())
        })?;
        self.get_project(id)
    }

    /// Cascades soft-delete with a shared `deleted_batch_id` to child projects, sections, and tasks.
    pub fn soft_delete_project(&self, id: &str) -> DomainResult<()> {
        self.with_immediate_tx(|| {
            let now = Utc::now().to_rfc3339();
            let batch_id = Uuid::new_v4().to_string();
            let changed = self.conn.execute(
                "UPDATE projects SET deleted_at = ?1, deleted_batch_id = ?2, updated_at = ?1
                 WHERE id = ?3 AND deleted_at IS NULL",
                params![now, batch_id, id],
            )?;
            if changed == 0 {
                return Err(DomainError::NotFound(format!("Projeto {id}")));
            }

            // Cascade to child projects
            self.conn.execute(
                "UPDATE projects SET deleted_at = ?1, deleted_batch_id = ?2, updated_at = ?1
                 WHERE parent_project_id = ?3 AND deleted_at IS NULL",
                params![now, batch_id, id],
            )?;
            // Cascade to sections in this project and child projects
            self.conn.execute(
                "UPDATE sections SET deleted_at = ?1, deleted_batch_id = ?2, updated_at = ?1
                 WHERE deleted_at IS NULL
                   AND (project_id = ?3 OR project_id IN (SELECT id FROM projects WHERE parent_project_id = ?3))",
                params![now, batch_id, id],
            )?;
            // Cascade to tasks in this project and child projects
            self.conn.execute(
                "UPDATE tasks SET deleted_at = ?1, deleted_batch_id = ?2, updated_at = ?1
                 WHERE deleted_at IS NULL
                   AND (project_id = ?3 OR project_id IN (SELECT id FROM projects WHERE parent_project_id = ?3))",
                params![now, batch_id, id],
            )?;

            self.bump_revision()?;
            Ok(())
        })
    }

    /// Revalidates parent/area invariants on restore; promotes to top-level if parent is deleted or nested.
    pub fn restore_project(&self, id: &str) -> DomainResult<Project> {
        self.with_immediate_tx(|| {
            let (existing_area, existing_parent, batch_id): (Option<String>, Option<String>, Option<String>) = self
                .conn
                .query_row(
                    "SELECT area_id, parent_project_id, deleted_batch_id FROM projects WHERE id = ?1",
                    params![id],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .optional()?
                .ok_or_else(|| DomainError::NotFound(format!("Projeto {id}")))?;

            let (safe_area, safe_parent) = self
                .validate_project_parent(Some(id), existing_area, existing_parent)
                .unwrap_or_default();

            let now = Utc::now().to_rfc3339();
            self.conn.execute(
                "UPDATE projects
                 SET deleted_at = NULL, deleted_batch_id = NULL, area_id = ?1, parent_project_id = ?2, updated_at = ?3
                 WHERE id = ?4",
                params![safe_area, safe_parent, now, id],
            )?;

            if let Some(bid) = batch_id {
                // Only restore child projects if this restored project is top-level
                if safe_parent.is_none() {
                    self.conn.execute(
                        "UPDATE projects SET deleted_at = NULL, deleted_batch_id = NULL, updated_at = ?1
                         WHERE deleted_batch_id = ?2 AND parent_project_id = ?3",
                        params![now, bid, id],
                    )?;
                }
                // Strictly scope section and task restoration to THIS project (and its restored children),
                // never touching sibling projects or standalone Area tasks that shared the same batch!
                self.conn.execute(
                    "UPDATE sections SET deleted_at = NULL, deleted_batch_id = NULL, updated_at = ?1
                     WHERE deleted_batch_id = ?2
                       AND (project_id = ?3 OR project_id IN (
                           SELECT id FROM projects WHERE parent_project_id = ?3 AND deleted_at IS NULL
                       ))",
                    params![now, bid, id],
                )?;
                self.conn.execute(
                    "UPDATE tasks SET deleted_at = NULL, deleted_batch_id = NULL, updated_at = ?1
                     WHERE deleted_batch_id = ?2
                       AND (project_id = ?3 OR project_id IN (
                           SELECT id FROM projects WHERE parent_project_id = ?3 AND deleted_at IS NULL
                       ))",
                    params![now, bid, id],
                )?;
            }

            self.bump_revision()?;
            Ok(())
        })?;
        self.get_project(id)
    }

    pub fn purge_project(&self, id: &str) -> DomainResult<()> {
        self.with_immediate_tx(|| {
            self.conn
                .execute("DELETE FROM projects WHERE id = ?1", params![id])?;
            self.bump_revision()?;
            Ok(())
        })
    }

    pub fn get_project(&self, id: &str) -> DomainResult<Project> {
        let mut project = self
            .conn
            .query_row(
                "SELECT id, name, notes, area_id, parent_project_id, deadline, status, position, created_at, updated_at, completed_at, deleted_at
                 FROM projects WHERE id = ?1",
                params![id],
                row_to_project,
            )
            .optional()?
            .ok_or_else(|| DomainError::NotFound(format!("Projeto {id}")))?;

        let (done, total) = self.compute_project_progress(&project.id)?;
        project.progress_done = done;
        project.progress_total = total;
        Ok(project)
    }

    pub fn list_projects(&self, include_completed: bool) -> DomainResult<Vec<Project>> {
        let sql = if include_completed {
            "SELECT id, name, notes, area_id, parent_project_id, deadline, status, position, created_at, updated_at, completed_at, deleted_at
             FROM projects
             WHERE deleted_at IS NULL
               AND (area_id IS NULL OR area_id IN (SELECT id FROM areas WHERE deleted_at IS NULL))
               AND (parent_project_id IS NULL OR parent_project_id IN (SELECT id FROM projects WHERE deleted_at IS NULL))
             ORDER BY position ASC, created_at ASC"
        } else {
            "SELECT id, name, notes, area_id, parent_project_id, deadline, status, position, created_at, updated_at, completed_at, deleted_at
             FROM projects
             WHERE deleted_at IS NULL AND status = 'active'
               AND (area_id IS NULL OR area_id IN (SELECT id FROM areas WHERE deleted_at IS NULL))
               AND (parent_project_id IS NULL OR parent_project_id IN (SELECT id FROM projects WHERE deleted_at IS NULL))
             ORDER BY position ASC, created_at ASC"
        };

        let mut stmt = self.conn.prepare(sql)?;
        let mut projects = stmt
            .query_map([], row_to_project)?
            .collect::<Result<Vec<_>, _>>()?;

        let progress_map = self.compute_all_project_progress()?;
        for project in &mut projects {
            if let Some(&(done, total)) = progress_map.get(&project.id) {
                project.progress_done = done;
                project.progress_total = total;
            }
        }
        Ok(projects)
    }

    fn validate_project_parent(
        &self,
        self_id: Option<&str>,
        area_id: Option<String>,
        parent_project_id: Option<String>,
    ) -> DomainResult<(Option<String>, Option<String>)> {
        if let Some(parent_id) = parent_project_id {
            if self_id == Some(parent_id.as_str()) {
                return Err(DomainError::InvalidInput(
                    "Projeto não pode ser pai de si mesmo".into(),
                ));
            }
            let parent_parent: Option<Option<String>> = self
                .conn
                .query_row(
                    "SELECT parent_project_id FROM projects WHERE id = ?1 AND deleted_at IS NULL",
                    params![parent_id],
                    |row| row.get(0),
                )
                .optional()?;

            match parent_parent {
                None => return Err(DomainError::NotFound(format!("Projeto pai {parent_id}"))),
                Some(Some(_)) => return Err(DomainError::MaxProjectDepthExceeded),
                Some(None) => {}
            }

            if let Some(current_id) = self_id {
                // Count ALL children (including soft-deleted) so restoring a child can never create 3 levels.
                let child_count: i64 = self.conn.query_row(
                    "SELECT COUNT(*) FROM projects WHERE parent_project_id = ?1",
                    params![current_id],
                    |row| row.get(0),
                )?;
                if child_count > 0 {
                    return Err(DomainError::MaxProjectDepthExceeded);
                }
            }

            return Ok((None, Some(parent_id)));
        }

        if let Some(ref aid) = area_id {
            let exists: Option<String> = self
                .conn
                .query_row(
                    "SELECT id FROM areas WHERE id = ?1 AND deleted_at IS NULL",
                    params![aid],
                    |row| row.get(0),
                )
                .optional()?;
            if exists.is_none() {
                return Err(DomainError::NotFound(format!("Área {aid}")));
            }
        }

        Ok((area_id, None))
    }

    fn compute_project_progress(&self, project_id: &str) -> DomainResult<(usize, usize)> {
        let (done, total): (i64, i64) = self.conn.query_row(
            "SELECT
                COALESCE(SUM(CASE WHEN status = 'completed' THEN 1 ELSE 0 END), 0),
                COUNT(*)
             FROM tasks
             WHERE deleted_at IS NULL
               AND status != 'canceled'
               AND (project_id = ?1 OR project_id IN (
                   SELECT id FROM projects WHERE parent_project_id = ?1 AND deleted_at IS NULL
               ))",
            params![project_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        Ok((done as usize, total as usize))
    }

    fn compute_all_project_progress(&self) -> DomainResult<HashMap<String, (usize, usize)>> {
        let mut direct: HashMap<String, (usize, usize)> = HashMap::new();
        {
            let mut stmt = self.conn.prepare(
                "SELECT project_id,
                        COALESCE(SUM(CASE WHEN status = 'completed' THEN 1 ELSE 0 END), 0),
                        COUNT(*)
                 FROM tasks
                 WHERE deleted_at IS NULL AND status != 'canceled' AND project_id IS NOT NULL
                 GROUP BY project_id",
            )?;
            let rows = stmt.query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, i64>(1)? as usize,
                    row.get::<_, i64>(2)? as usize,
                ))
            })?;
            for row in rows {
                let (pid, done, total) = row?;
                direct.insert(pid, (done, total));
            }
        }

        let mut aggregated = direct.clone();
        let mut stmt = self.conn.prepare(
            "SELECT id, parent_project_id FROM projects WHERE deleted_at IS NULL AND parent_project_id IS NOT NULL",
        )?;
        let child_links = stmt.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?;
        for link in child_links {
            let (child_id, parent_id) = link?;
            if let Some(&(cd, ct)) = direct.get(&child_id) {
                let entry = aggregated.entry(parent_id).or_insert((0, 0));
                entry.0 += cd;
                entry.1 += ct;
            }
        }

        Ok(aggregated)
    }

    // -------------------------------------------------------------------------
    // Sections
    // -------------------------------------------------------------------------

    pub fn create_section(&self, project_id: &str, name: &str) -> DomainResult<Section> {
        let name = name.trim();
        if name.is_empty() {
            return Err(DomainError::InvalidInput(
                "Nome da Seção não pode ser vazio".into(),
            ));
        }

        let id = Uuid::new_v4().to_string();
        let now = Utc::now();

        self.with_immediate_tx(|| {
            let proj = self.get_project(project_id)?;
            if proj.deleted_at.is_some() {
                return Err(DomainError::NotFound(format!("Projeto {project_id}")));
            }
            let position = self.next_position("sections")?;
            self.conn.execute(
                "INSERT INTO sections (id, project_id, name, position, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![id, project_id, name, position, now.to_rfc3339(), now.to_rfc3339()],
            )?;
            self.bump_revision()?;
            Ok(())
        })?;
        self.get_section(&id)
    }

    pub fn rename_section(&self, id: &str, name: &str) -> DomainResult<Section> {
        let name = name.trim();
        if name.is_empty() {
            return Err(DomainError::InvalidInput(
                "Nome da Seção não pode ser vazio".into(),
            ));
        }
        self.with_immediate_tx(|| {
            let now = Utc::now().to_rfc3339();
            let changed = self.conn.execute(
                "UPDATE sections SET name = ?1, updated_at = ?2 WHERE id = ?3 AND deleted_at IS NULL",
                params![name, now, id],
            )?;
            if changed == 0 {
                return Err(DomainError::NotFound(format!("Seção {id}")));
            }
            self.bump_revision()?;
            Ok(())
        })?;
        self.get_section(id)
    }

    pub fn soft_delete_section(&self, id: &str) -> DomainResult<()> {
        self.with_immediate_tx(|| {
            let now = Utc::now().to_rfc3339();
            let changed = self.conn.execute(
                "UPDATE sections SET deleted_at = ?1, updated_at = ?1 WHERE id = ?2 AND deleted_at IS NULL",
                params![now, id],
            )?;
            if changed == 0 {
                return Err(DomainError::NotFound(format!("Seção {id}")));
            }
            self.conn.execute(
                "UPDATE tasks SET section_id = NULL, updated_at = ?1 WHERE section_id = ?2",
                params![now, id],
            )?;
            self.bump_revision()?;
            Ok(())
        })
    }

    pub fn get_section(&self, id: &str) -> DomainResult<Section> {
        self.conn
            .query_row(
                "SELECT id, project_id, name, position, created_at, updated_at, deleted_at FROM sections WHERE id = ?1",
                params![id],
                row_to_section,
            )
            .optional()?
            .ok_or_else(|| DomainError::NotFound(format!("Seção {id}")))
    }

    pub fn list_sections(&self, project_id: Option<&str>) -> DomainResult<Vec<Section>> {
        if let Some(pid) = project_id {
            let mut stmt = self.conn.prepare(
                "SELECT id, project_id, name, position, created_at, updated_at, deleted_at
                 FROM sections WHERE deleted_at IS NULL AND project_id = ?1
                 ORDER BY position ASC, created_at ASC",
            )?;
            let rows = stmt
                .query_map(params![pid], row_to_section)?
                .collect::<Result<Vec<_>, _>>()?;
            Ok(rows)
        } else {
            let mut stmt = self.conn.prepare(
                "SELECT id, project_id, name, position, created_at, updated_at, deleted_at
                 FROM sections WHERE deleted_at IS NULL
                 ORDER BY position ASC, created_at ASC",
            )?;
            let rows = stmt
                .query_map([], row_to_section)?
                .collect::<Result<Vec<_>, _>>()?;
            Ok(rows)
        }
    }

    // -------------------------------------------------------------------------
    // Tags (Unicode case-insensitive deduplication)
    // -------------------------------------------------------------------------

    pub fn ensure_tag(&self, name: &str) -> DomainResult<Tag> {
        let clean = name.trim().trim_start_matches('@');
        if clean.is_empty() {
            return Err(DomainError::InvalidInput(
                "Nome da Tag não pode ser vazio".into(),
            ));
        }
        let target_lower = clean.to_lowercase();
        let all = self.list_tags()?;
        if let Some(found) = all.into_iter().find(|t| t.name.to_lowercase() == target_lower) {
            return Ok(found);
        }

        let id = Uuid::new_v4().to_string();
        self.conn.execute(
            "INSERT INTO tags (id, name, color) VALUES (?1, ?2, NULL)",
            params![id, clean],
        )?;
        self.bump_revision()?;
        Ok(Tag {
            id,
            name: clean.to_string(),
            color: None,
        })
    }

    pub fn list_tags(&self) -> DomainResult<Vec<Tag>> {
        let mut stmt = self
            .conn
            .prepare("SELECT id, name, color FROM tags ORDER BY name COLLATE NOCASE ASC")?;
        let rows = stmt
            .query_map([], |row| {
                Ok(Tag {
                    id: row.get(0)?,
                    name: row.get(1)?,
                    color: row.get(2)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    // -------------------------------------------------------------------------
    // Tasks & Checklists
    // -------------------------------------------------------------------------

    pub fn create_task(&self, input: CreateTaskInput) -> DomainResult<Task> {
        let title = input.title.trim();
        if title.is_empty() {
            return Err(DomainError::InvalidInput(
                "Título da Tarefa não pode ser vazio".into(),
            ));
        }
        if let Some(tb) = input.time_block {
            tb.validate().map_err(DomainError::InvalidTimeBlock)?;
        }

        let id = Uuid::new_v4().to_string();

        self.with_immediate_tx(|| {
            self.validate_task_container(&input.area_id, &input.project_id, &input.section_id)?;

            let area_id = if input.project_id.is_some() {
                None
            } else {
                input.area_id
            };

            let mut schedule_state = match input.schedule_state {
                Some(ScheduleState::Scheduled) if input.planned_date.is_none() => {
                    return Err(DomainError::InvalidInput(
                        "Estado 'scheduled' exige planned_date definida".into(),
                    ));
                }
                Some(s) => s,
                None => {
                    if input.planned_date.is_some() {
                        ScheduleState::Scheduled
                    } else if input.project_id.is_some() || area_id.is_some() {
                        ScheduleState::Anytime
                    } else {
                        ScheduleState::Inbox
                    }
                }
            };

            // A task inside a Project or Area is never left in Inbox state.
            if schedule_state == ScheduleState::Inbox && (input.project_id.is_some() || area_id.is_some()) {
                schedule_state = ScheduleState::Anytime;
            }

            let planned_date = if schedule_state == ScheduleState::Scheduled {
                input.planned_date
            } else {
                None
            };
            let time_block = if planned_date.is_some() {
                input.time_block
            } else {
                None
            };

            let recurrence_json = match input.recurrence {
                Some(ref r) => Some(serde_json::to_string(r)?),
                None => None,
            };

            let now = Utc::now();
            let position = self.next_position("tasks")?;

            self.conn.execute(
                "INSERT INTO tasks (
                    id, title, notes, status, priority, schedule_state, planned_date,
                    time_block_start, time_block_duration, deadline, recurrence_json,
                    area_id, project_id, section_id, position, created_at, updated_at
                 ) VALUES (?1, ?2, ?3, 'open', ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)",
                params![
                    id,
                    title,
                    input.notes,
                    input.priority.as_str(),
                    schedule_state.as_str(),
                    planned_date.map(|d| d.format("%Y-%m-%d").to_string()),
                    time_block.map(|tb| tb.start_minute as i64),
                    time_block.map(|tb| tb.duration_minutes as i64),
                    input.deadline.map(|d| d.format("%Y-%m-%d").to_string()),
                    recurrence_json,
                    area_id,
                    input.project_id,
                    input.section_id,
                    position,
                    now.to_rfc3339(),
                    now.to_rfc3339(),
                ],
            )?;

            if !input.tag_names.is_empty() {
                self.set_task_tags(&id, &input.tag_names)?;
            }

            for (idx, item_title) in input.checklist_titles.iter().enumerate() {
                let trimmed = item_title.trim();
                if !trimmed.is_empty() {
                    let item_id = Uuid::new_v4().to_string();
                    self.conn.execute(
                        "INSERT INTO checklist_items (id, task_id, title, completed, position) VALUES (?1, ?2, ?3, 0, ?4)",
                        params![item_id, id, trimmed, idx as i64],
                    )?;
                }
            }

            self.bump_revision()?;
            Ok(())
        })?;
        self.get_task(&id)
    }

    pub fn update_task(&self, id: &str, input: UpdateTaskInput) -> DomainResult<Task> {
        self.with_immediate_tx(|| {
            let existing = self.get_task(id)?;

            let title = match input.title {
                Some(t) => {
                    let trimmed = t.trim().to_string();
                    if trimmed.is_empty() {
                        return Err(DomainError::InvalidInput(
                            "Título da Tarefa não pode ser vazio".into(),
                        ));
                    }
                    trimmed
                }
                None => existing.title,
            };
            let notes = input.notes.unwrap_or(existing.notes);
            let priority = input.priority.unwrap_or(existing.priority);

            let planned_changed = input.planned_date.is_some();
            let mut planned_date = match input.planned_date {
                Some(d) => d,
                None => existing.planned_date,
            };
            let mut time_block = match input.time_block {
                Some(tb) => tb,
                None => existing.time_block,
            };
            if let Some(tb) = time_block {
                tb.validate().map_err(DomainError::InvalidTimeBlock)?;
            }

            let mut schedule_state = match input.schedule_state {
                Some(ScheduleState::Scheduled) if planned_date.is_none() => {
                    return Err(DomainError::InvalidInput(
                        "Estado 'scheduled' exige planned_date definida".into(),
                    ));
                }
                Some(s) => s,
                None => {
                    if planned_changed {
                        if planned_date.is_some() {
                            ScheduleState::Scheduled
                        } else if existing.project_id.is_some() || existing.area_id.is_some() {
                            ScheduleState::Anytime
                        } else {
                            ScheduleState::Inbox
                        }
                    } else {
                        existing.schedule_state
                    }
                }
            };

            let project_changed = input.project_id.is_some();
            let area_changed = input.area_id.is_some();
            let section_changed = input.section_id.is_some();

            let mut project_id = match input.project_id {
                Some(p) => p,
                None => existing.project_id,
            };
            let mut area_id = match input.area_id {
                Some(a) => a,
                None => existing.area_id,
            };
            let mut section_id = match input.section_id {
                Some(s) => s,
                None => existing.section_id,
            };

            if project_changed && project_id.is_some() {
                area_id = None;
                if section_id.is_some()
                    && !section_changed
                    && let Some(ref sid) = section_id
                {
                    let sec = self.get_section(sid).ok();
                    if sec.as_ref().map(|s| s.project_id.as_str()) != project_id.as_deref() {
                        section_id = None;
                    }
                }
            } else if area_changed && area_id.is_some() {
                project_id = None;
                section_id = None;
            }

            if project_id.is_none() {
                section_id = None;
            }

            if schedule_state == ScheduleState::Inbox && (project_id.is_some() || area_id.is_some()) {
                schedule_state = ScheduleState::Anytime;
            }

            if schedule_state != ScheduleState::Scheduled {
                planned_date = None;
                time_block = None;
            }

            if project_changed || area_changed || section_changed {
                self.validate_task_container(&area_id, &project_id, &section_id)?;
            }

            let deadline = match input.deadline {
                Some(d) => d,
                None => existing.deadline,
            };
            let recurrence = match input.recurrence {
                Some(r) => r,
                None => existing.recurrence,
            };
            let recurrence_json = match recurrence {
                Some(ref r) => Some(serde_json::to_string(r)?),
                None => None,
            };

            let now = Utc::now();
            self.conn.execute(
                "UPDATE tasks SET
                    title = ?1, notes = ?2, priority = ?3, schedule_state = ?4,
                    planned_date = ?5, time_block_start = ?6, time_block_duration = ?7,
                    deadline = ?8, recurrence_json = ?9, area_id = ?10, project_id = ?11,
                    section_id = ?12, updated_at = ?13
                 WHERE id = ?14",
                params![
                    title,
                    notes,
                    priority.as_str(),
                    schedule_state.as_str(),
                    planned_date.map(|d| d.format("%Y-%m-%d").to_string()),
                    time_block.map(|tb| tb.start_minute as i64),
                    time_block.map(|tb| tb.duration_minutes as i64),
                    deadline.map(|d| d.format("%Y-%m-%d").to_string()),
                    recurrence_json,
                    area_id,
                    project_id,
                    section_id,
                    now.to_rfc3339(),
                    id,
                ],
            )?;

            if let Some(tag_names) = input.tag_names {
                self.set_task_tags(id, &tag_names)?;
            }

            self.bump_revision()?;
            Ok(())
        })?;
        self.get_task(id)
    }

    /// Idempotent completion: only transitions `open -> completed` and spawns at most one next occurrence.
    pub fn complete_task(
        &self,
        id: &str,
        today: NaiveDate,
    ) -> DomainResult<CompleteTaskResult> {
        let mut next_occurrence = None;

        self.with_immediate_tx(|| {
            let task = self.get_task(id)?;
            if task.deleted_at.is_some() {
                return Err(DomainError::NotFound(format!("Tarefa {id}")));
            }
            if task.status != TaskStatus::Open {
                return Ok(());
            }

            let now = Utc::now().to_rfc3339();
            let changed = self.conn.execute(
                "UPDATE tasks SET status = 'completed', completed_at = ?1, updated_at = ?1
                 WHERE id = ?2 AND status = 'open' AND deleted_at IS NULL",
                params![now, id],
            )?;

            if changed == 1 {
                if let Some(ref rule) = task.recurrence {
                    // Guard against `complete -> reopen -> complete` duplicating an already-spawned occurrence.
                    let existing_spawn: Option<String> = self
                        .conn
                        .query_row(
                            "SELECT spawned_next_id FROM tasks WHERE id = ?1",
                            params![id],
                            |r| r.get(0),
                        )
                        .optional()?
                        .flatten();
                    let spawn_still_alive = match existing_spawn {
                        Some(ref sid) => self
                            .conn
                            .query_row(
                                "SELECT id FROM tasks WHERE id = ?1 AND deleted_at IS NULL",
                                params![sid],
                                |r| r.get::<_, String>(0),
                            )
                            .optional()?
                            .is_some(),
                        None => false,
                    };

                    if !spawn_still_alive {
                        let next_date = next_occurrence_date(rule, task.planned_date, today);
                        let next_deadline = match (task.planned_date, task.deadline) {
                            (Some(p), Some(dl)) => Some(next_date + (dl - p)),
                            (None, Some(dl)) => Some(next_date + (dl - today)),
                            _ => None,
                        };
                        let next_input = CreateTaskInput {
                            title: task.title.clone(),
                            notes: task.notes.clone(),
                            priority: task.priority,
                            schedule_state: Some(ScheduleState::Scheduled),
                            planned_date: Some(next_date),
                            time_block: task.time_block,
                            deadline: next_deadline,
                            recurrence: Some(rule.clone()),
                            area_id: task.area_id.clone(),
                            project_id: task.project_id.clone(),
                            section_id: task.section_id.clone(),
                            tag_names: task.tags.iter().map(|t| t.name.clone()).collect(),
                            checklist_titles: task.checklist.iter().map(|c| c.title.clone()).collect(),
                        };
                        let spawned = self.create_task(next_input)?;
                        self.conn.execute(
                            "UPDATE tasks SET spawned_next_id = ?1 WHERE id = ?2",
                            params![spawned.id, id],
                        )?;
                        next_occurrence = Some(spawned);
                    }
                }
                self.bump_revision()?;
            }
            Ok(())
        })?;

        Ok(CompleteTaskResult {
            completed_task: self.get_task(id)?,
            next_occurrence,
        })
    }

    pub fn reopen_task(&self, id: &str) -> DomainResult<Task> {
        self.with_immediate_tx(|| {
            let now = Utc::now().to_rfc3339();
            let changed = self.conn.execute(
                "UPDATE tasks SET status = 'open', completed_at = NULL, updated_at = ?1
                 WHERE id = ?2 AND deleted_at IS NULL",
                params![now, id],
            )?;
            if changed == 0 {
                return Err(DomainError::NotFound(format!("Tarefa {id}")));
            }
            self.bump_revision()?;
            Ok(())
        })?;
        self.get_task(id)
    }

    pub fn cancel_task(&self, id: &str) -> DomainResult<Task> {
        self.with_immediate_tx(|| {
            let task = self.get_task(id)?;
            if task.deleted_at.is_some() {
                return Err(DomainError::NotFound(format!("Tarefa {id}")));
            }
            let now = Utc::now().to_rfc3339();
            let changed = self.conn.execute(
                "UPDATE tasks SET status = 'canceled', completed_at = ?1, updated_at = ?1
                 WHERE id = ?2 AND status = 'open' AND deleted_at IS NULL",
                params![now, id],
            )?;
            if changed == 1 {
                self.bump_revision()?;
            }
            Ok(())
        })?;
        self.get_task(id)
    }

    pub fn soft_delete_task(&self, id: &str) -> DomainResult<()> {
        self.with_immediate_tx(|| {
            let now = Utc::now().to_rfc3339();
            let changed = self.conn.execute(
                "UPDATE tasks SET deleted_at = ?1, deleted_batch_id = NULL, updated_at = ?1
                 WHERE id = ?2 AND deleted_at IS NULL",
                params![now, id],
            )?;
            if changed == 0 {
                return Err(DomainError::NotFound(format!("Tarefa {id}")));
            }
            self.bump_revision()?;
            Ok(())
        })
    }

    pub fn restore_task(&self, id: &str) -> DomainResult<Task> {
        self.with_immediate_tx(|| {
            let existing = self.get_task(id)?;
            let project_alive = match &existing.project_id {
                Some(pid) => self.get_project(pid).ok().is_some_and(|p| p.deleted_at.is_none()),
                None => true,
            };
            let area_alive = match &existing.area_id {
                Some(aid) => self.get_area(aid).ok().is_some_and(|a| a.deleted_at.is_none()),
                None => true,
            };
            let section_alive = if project_alive {
                match &existing.section_id {
                    Some(sid) => self.get_section(sid).ok().is_some_and(|s| s.deleted_at.is_none()),
                    None => true,
                }
            } else {
                false
            };
            let now = Utc::now().to_rfc3339();
            let next_project = if project_alive { existing.project_id } else { None };
            let next_section = if section_alive { existing.section_id } else { None };
            let next_area = if area_alive { existing.area_id } else { None };

            self.conn.execute(
                "UPDATE tasks
                 SET deleted_at = NULL, deleted_batch_id = NULL, project_id = ?1, section_id = ?2, area_id = ?3, updated_at = ?4
                 WHERE id = ?5",
                params![next_project, next_section, next_area, now, id],
            )?;
            self.bump_revision()?;
            Ok(())
        })?;
        self.get_task(id)
    }

    pub fn purge_task(&self, id: &str) -> DomainResult<()> {
        self.with_immediate_tx(|| {
            self.conn
                .execute("DELETE FROM tasks WHERE id = ?1", params![id])?;
            self.bump_revision()?;
            Ok(())
        })
    }

    pub fn empty_trash(&self) -> DomainResult<()> {
        self.with_immediate_tx(|| {
            self.conn
                .execute("DELETE FROM tasks WHERE deleted_at IS NOT NULL", [])?;
            self.conn
                .execute("DELETE FROM checklist_items WHERE deleted_at IS NOT NULL", [])?;
            self.conn
                .execute("DELETE FROM sections WHERE deleted_at IS NOT NULL", [])?;
            self.conn
                .execute("DELETE FROM projects WHERE deleted_at IS NOT NULL", [])?;
            self.conn
                .execute("DELETE FROM areas WHERE deleted_at IS NOT NULL", [])?;
            self.conn
                .execute("DELETE FROM habit_checkins WHERE deleted_at IS NOT NULL", [])?;
            self.conn
                .execute("DELETE FROM habits WHERE deleted_at IS NOT NULL", [])?;
            self.conn
                .execute("DELETE FROM countdowns WHERE deleted_at IS NOT NULL", [])?;
            self.bump_revision()?;
            Ok(())
        })
    }

    pub fn add_checklist_item(&self, task_id: &str, title: &str) -> DomainResult<ChecklistItem> {
        let title = title.trim();
        if title.is_empty() {
            return Err(DomainError::InvalidInput(
                "Texto do passo do Checklist não pode ser vazio".into(),
            ));
        }

        let id = Uuid::new_v4().to_string();
        let mut pos = 0i64;

        self.with_immediate_tx(|| {
            let task = self.get_task(task_id)?;
            if task.deleted_at.is_some() {
                return Err(DomainError::NotFound(format!("Tarefa {task_id}")));
            }
            pos = self.conn.query_row(
                "SELECT COALESCE(MAX(position), -1) + 1 FROM checklist_items WHERE task_id = ?1",
                params![task_id],
                |row| row.get(0),
            )?;
            self.conn.execute(
                "INSERT INTO checklist_items (id, task_id, title, completed, position, deleted_at)
                 VALUES (?1, ?2, ?3, 0, ?4, NULL)",
                params![id, task_id, title, pos],
            )?;
            self.bump_revision()?;
            Ok(())
        })?;

        Ok(ChecklistItem {
            id,
            task_id: task_id.to_string(),
            title: title.to_string(),
            completed: false,
            position: pos,
        })
    }

    pub fn toggle_checklist_item(&self, item_id: &str) -> DomainResult<ChecklistItem> {
        let mut result = None;
        self.with_immediate_tx(|| {
            let item = self
                .conn
                .query_row(
                    "SELECT id, task_id, title, completed, position
                     FROM checklist_items WHERE id = ?1 AND deleted_at IS NULL",
                    params![item_id],
                    |row| {
                        Ok(ChecklistItem {
                            id: row.get(0)?,
                            task_id: row.get(1)?,
                            title: row.get(2)?,
                            completed: row.get::<_, i64>(3)? != 0,
                            position: row.get(4)?,
                        })
                    },
                )
                .optional()?
                .ok_or_else(|| DomainError::NotFound(format!("Item de checklist {item_id}")))?;

            let next = !item.completed;
            self.conn.execute(
                "UPDATE checklist_items SET completed = ?1 WHERE id = ?2",
                params![if next { 1 } else { 0 }, item_id],
            )?;
            self.bump_revision()?;
            result = Some(ChecklistItem {
                completed: next,
                ..item
            });
            Ok(())
        })?;
        Ok(result.expect("updated checklist item"))
    }

    /// Soft-deletes a checklist item (ADR-0004 compliant).
    pub fn delete_checklist_item(&self, item_id: &str) -> DomainResult<()> {
        self.with_immediate_tx(|| {
            let now = Utc::now().to_rfc3339();
            let changed = self.conn.execute(
                "UPDATE checklist_items SET deleted_at = ?1 WHERE id = ?2 AND deleted_at IS NULL",
                params![now, item_id],
            )?;
            if changed == 0 {
                return Err(DomainError::NotFound(format!(
                    "Item de checklist {item_id}"
                )));
            }
            self.bump_revision()?;
            Ok(())
        })
    }

    pub fn get_task(&self, id: &str) -> DomainResult<Task> {
        let mut task = self
            .conn
            .query_row(
                "SELECT id, title, notes, status, priority, schedule_state, planned_date,
                        time_block_start, time_block_duration, deadline, recurrence_json,
                        area_id, project_id, section_id, position, created_at, updated_at,
                        completed_at, deleted_at
                 FROM tasks WHERE id = ?1",
                params![id],
                row_to_task_base,
            )
            .optional()?
            .ok_or_else(|| DomainError::NotFound(format!("Tarefa {id}")))?;
        self.hydrate_tasks(std::slice::from_mut(&mut task))?;
        Ok(task)
    }

    // -------------------------------------------------------------------------
    // Views & Queries
    // -------------------------------------------------------------------------

    pub fn get_today(&self, today: NaiveDate) -> DomainResult<TodayView> {
        let today_str = today.format("%Y-%m-%d").to_string();
        let soon_str = (today + Duration::days(3)).format("%Y-%m-%d").to_string();

        let overdue_tasks = self.query_tasks(
            &format!(
                "WHERE deleted_at IS NULL AND status = 'open' {ACTIVE_CONTAINER_FILTER}
                   AND schedule_state = 'scheduled' AND planned_date < ?1
                 ORDER BY planned_date ASC, priority ASC, position ASC"
            ),
            params![today_str],
        )?;

        let today_tasks = self.query_tasks(
            &format!(
                "WHERE deleted_at IS NULL AND status = 'open' {ACTIVE_CONTAINER_FILTER}
                   AND schedule_state = 'scheduled' AND planned_date = ?1
                 ORDER BY
                   CASE WHEN time_block_start IS NULL THEN 1 ELSE 0 END ASC,
                   time_block_start ASC,
                   priority ASC,
                   position ASC"
            ),
            params![today_str],
        )?;

        let deadline_alerts = self.query_tasks(
            &format!(
                "WHERE deleted_at IS NULL AND status = 'open' {ACTIVE_CONTAINER_FILTER}
                   AND deadline IS NOT NULL AND deadline <= ?1
                   AND NOT (schedule_state = 'scheduled' AND planned_date <= ?2)
                 ORDER BY deadline ASC, priority ASC"
            ),
            params![soon_str, today_str],
        )?;

        let habits_today = self.list_habits_for_today(today)?;
        let pinned_countdowns = self.list_pinned_countdowns(today)?;
        let active_focus = self.get_active_focus_session()?;

        Ok(TodayView {
            date: today,
            overdue_tasks,
            today_tasks,
            deadline_alerts,
            habits_today,
            pinned_countdowns,
            active_focus,
        })
    }

    pub fn list_inbox(&self) -> DomainResult<Vec<Task>> {
        self.query_tasks(
            &format!(
                "WHERE deleted_at IS NULL AND status = 'open' {ACTIVE_CONTAINER_FILTER}
                   AND schedule_state = 'inbox'
                 ORDER BY position ASC, created_at DESC"
            ),
            [],
        )
    }

    pub fn list_upcoming(&self, today: NaiveDate) -> DomainResult<Vec<Task>> {
        let today_str = today.format("%Y-%m-%d").to_string();
        self.query_tasks(
            &format!(
                "WHERE deleted_at IS NULL AND status = 'open' {ACTIVE_CONTAINER_FILTER}
                   AND schedule_state = 'scheduled' AND planned_date > ?1
                 ORDER BY planned_date ASC, time_block_start ASC, priority ASC, position ASC"
            ),
            params![today_str],
        )
    }

    pub fn list_anytime(&self) -> DomainResult<Vec<Task>> {
        self.query_tasks(
            &format!(
                "WHERE deleted_at IS NULL AND status = 'open' {ACTIVE_CONTAINER_FILTER}
                   AND schedule_state IN ('anytime', 'scheduled')
                 ORDER BY priority ASC, planned_date ASC, position ASC"
            ),
            [],
        )
    }

    pub fn list_someday(&self) -> DomainResult<Vec<Task>> {
        self.query_tasks(
            &format!(
                "WHERE deleted_at IS NULL AND status = 'open' {ACTIVE_CONTAINER_FILTER}
                   AND schedule_state = 'someday'
                 ORDER BY position ASC, created_at DESC"
            ),
            [],
        )
    }

    pub fn list_logbook(&self, limit: usize) -> DomainResult<Vec<Task>> {
        self.query_tasks(
            "WHERE deleted_at IS NULL AND status IN ('completed', 'canceled')
             ORDER BY completed_at DESC LIMIT ?1",
            params![limit as i64],
        )
    }

    pub fn list_by_project(
        &self,
        project_id: &str,
        include_completed: bool,
    ) -> DomainResult<Vec<Task>> {
        if include_completed {
            self.query_tasks(
                "WHERE deleted_at IS NULL AND project_id = ?1
                 ORDER BY CASE WHEN status = 'open' THEN 0 ELSE 1 END ASC, position ASC, created_at ASC",
                params![project_id],
            )
        } else {
            self.query_tasks(
                "WHERE deleted_at IS NULL AND status = 'open' AND project_id = ?1
                 ORDER BY position ASC, created_at ASC",
                params![project_id],
            )
        }
    }

    pub fn list_by_area(&self, area_id: &str) -> DomainResult<Vec<Task>> {
        self.query_tasks(
            "WHERE deleted_at IS NULL AND status = 'open' AND area_id = ?1
             ORDER BY priority ASC, position ASC",
            params![area_id],
        )
    }

    pub fn list_by_tag(&self, tag_name: &str) -> DomainResult<Vec<Task>> {
        let clean_lower = tag_name.trim().trim_start_matches('@').to_lowercase();
        let all_tags = self.list_tags()?;
        let matching_ids: Vec<String> = all_tags
            .into_iter()
            .filter(|t| t.name.to_lowercase() == clean_lower)
            .map(|t| t.id)
            .collect();
        if matching_ids.is_empty() {
            return Ok(Vec::new());
        }
        let mut results = Vec::new();
        for tid in matching_ids {
            let batch = self.query_tasks(
                &format!(
                    "WHERE deleted_at IS NULL AND status = 'open' {ACTIVE_CONTAINER_FILTER}
                       AND id IN (SELECT task_id FROM task_tags WHERE tag_id = ?1)
                     ORDER BY priority ASC, planned_date ASC, position ASC"
                ),
                params![tid],
            )?;
            results.extend(batch);
        }
        Ok(results)
    }

    /// Applies Unicode case-insensitive search without truncating the table before filtering.
    pub fn search_tasks(&self, query: &str) -> DomainResult<Vec<Task>> {
        let needle = query.trim().to_lowercase();
        if needle.is_empty() {
            return Ok(Vec::new());
        }
        let all = self.query_tasks(
            &format!(
                "WHERE deleted_at IS NULL {ACTIVE_CONTAINER_FILTER}
                 ORDER BY CASE WHEN status = 'open' THEN 0 ELSE 1 END ASC, updated_at DESC"
            ),
            [],
        )?;
        Ok(all
            .into_iter()
            .filter(|t| {
                t.title.to_lowercase().contains(&needle) || t.notes.to_lowercase().contains(&needle)
            })
            .take(100)
            .collect())
    }

    pub fn get_eisenhower_matrix(&self) -> DomainResult<EisenhowerMatrix> {
        let open = self.query_tasks(
            &format!(
                "WHERE deleted_at IS NULL AND status = 'open' {ACTIVE_CONTAINER_FILTER}
                   AND schedule_state != 'someday'
                 ORDER BY
                   CASE WHEN deadline IS NULL THEN 1 ELSE 0 END ASC,
                   deadline ASC,
                   planned_date ASC,
                   position ASC"
            ),
            [],
        )?;

        let mut matrix = EisenhowerMatrix {
            q1_do_first: Vec::new(),
            q2_schedule: Vec::new(),
            q3_delegate: Vec::new(),
            q4_eliminate: Vec::new(),
        };
        for task in open {
            match task.priority {
                Priority::P1 => matrix.q1_do_first.push(task),
                Priority::P2 => matrix.q2_schedule.push(task),
                Priority::P3 => matrix.q3_delegate.push(task),
                Priority::P4 => matrix.q4_eliminate.push(task),
            }
        }
        Ok(matrix)
    }

    pub fn list_trash(&self) -> DomainResult<TrashBundle> {
        let tasks = self.query_tasks(
            "WHERE deleted_at IS NOT NULL ORDER BY deleted_at DESC",
            [],
        )?;

        let mut stmt_p = self.conn.prepare(
            "SELECT id, name, notes, area_id, parent_project_id, deadline, status, position, created_at, updated_at, completed_at, deleted_at
             FROM projects WHERE deleted_at IS NOT NULL ORDER BY deleted_at DESC",
        )?;
        let projects = stmt_p
            .query_map([], row_to_project)?
            .collect::<Result<Vec<_>, _>>()?;

        let mut stmt_a = self.conn.prepare(
            "SELECT id, name, position, created_at, updated_at, deleted_at
             FROM areas WHERE deleted_at IS NOT NULL ORDER BY deleted_at DESC",
        )?;
        let areas = stmt_a
            .query_map([], row_to_area)?
            .collect::<Result<Vec<_>, _>>()?;

        let habits = self.list_deleted_habits()?;
        let countdowns = self.list_deleted_countdowns()?;

        Ok(TrashBundle {
            tasks,
            projects,
            areas,
            habits,
            countdowns,
        })
    }

    pub fn get_structure(&self) -> DomainResult<StructureSummary> {
        Ok(StructureSummary {
            areas: self.list_areas()?,
            projects: self.list_projects(false)?,
            sections: self.list_sections(None)?,
            tags: self.list_tags()?,
        })
    }

    pub fn get_sidebar_counts(&self, today: NaiveDate) -> DomainResult<SidebarCounts> {
        let today_str = today.format("%Y-%m-%d").to_string();
        let inbox: i64 = self.conn.query_row(
            &format!("SELECT COUNT(*) FROM tasks WHERE deleted_at IS NULL AND status = 'open' {ACTIVE_CONTAINER_FILTER} AND schedule_state = 'inbox'"),
            [],
            |r| r.get(0),
        )?;
        let today_count: i64 = self.conn.query_row(
            &format!("SELECT COUNT(*) FROM tasks WHERE deleted_at IS NULL AND status = 'open' {ACTIVE_CONTAINER_FILTER} AND schedule_state = 'scheduled' AND planned_date <= ?1"),
            params![today_str],
            |r| r.get(0),
        )?;
        let upcoming: i64 = self.conn.query_row(
            &format!("SELECT COUNT(*) FROM tasks WHERE deleted_at IS NULL AND status = 'open' {ACTIVE_CONTAINER_FILTER} AND schedule_state = 'scheduled' AND planned_date > ?1"),
            params![today_str],
            |r| r.get(0),
        )?;
        let anytime: i64 = self.conn.query_row(
            &format!("SELECT COUNT(*) FROM tasks WHERE deleted_at IS NULL AND status = 'open' {ACTIVE_CONTAINER_FILTER} AND schedule_state IN ('anytime', 'scheduled')"),
            [],
            |r| r.get(0),
        )?;
        let someday: i64 = self.conn.query_row(
            &format!("SELECT COUNT(*) FROM tasks WHERE deleted_at IS NULL AND status = 'open' {ACTIVE_CONTAINER_FILTER} AND schedule_state = 'someday'"),
            [],
            |r| r.get(0),
        )?;
        let eisenhower_open: i64 = self.conn.query_row(
            &format!("SELECT COUNT(*) FROM tasks WHERE deleted_at IS NULL AND status = 'open' {ACTIVE_CONTAINER_FILTER} AND schedule_state != 'someday'"),
            [],
            |r| r.get(0),
        )?;
        let trash_tasks: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM tasks WHERE deleted_at IS NOT NULL",
            [],
            |r| r.get(0),
        )?;
        let trash_projects: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM projects WHERE deleted_at IS NOT NULL",
            [],
            |r| r.get(0),
        )?;
        let trash_areas: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM areas WHERE deleted_at IS NOT NULL",
            [],
            |r| r.get(0),
        )?;
        let trash_habits: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM habits WHERE deleted_at IS NOT NULL",
            [],
            |r| r.get(0),
        )?;
        let trash_countdowns: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM countdowns WHERE deleted_at IS NOT NULL",
            [],
            |r| r.get(0),
        )?;
        let habits_due_today = self
            .list_habits_for_today(today)?
            .into_iter()
            .filter(|h| {
                h.today_checkin
                    .as_ref()
                    .map(|c| c.status != CheckinStatus::Done && c.status != CheckinStatus::Skipped)
                    .unwrap_or(true)
            })
            .count();
        let countdowns_count: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM countdowns WHERE deleted_at IS NULL",
            [],
            |r| r.get(0),
        )?;
        let active_focus = self.get_active_focus_session()?.is_some();

        Ok(SidebarCounts {
            inbox: inbox as usize,
            today: today_count as usize,
            upcoming: upcoming as usize,
            anytime: anytime as usize,
            someday: someday as usize,
            eisenhower_open: eisenhower_open as usize,
            habits_due_today,
            countdowns: countdowns_count as usize,
            active_focus,
            trash: (trash_tasks + trash_projects + trash_areas + trash_habits + trash_countdowns)
                as usize,
        })
    }

    /// Atomically resolves/creates optional Project & Section and inserts the Task in a single transaction.
    #[allow(clippy::too_many_arguments)]
    pub fn quick_add_resolved(
        &self,
        title: String,
        priority: Priority,
        schedule_state: Option<ScheduleState>,
        planned_date: Option<NaiveDate>,
        time_block: Option<TimeBlock>,
        deadline: Option<NaiveDate>,
        recurrence: Option<RecurrenceRule>,
        project_path: Option<&[String]>,
        section_name: Option<&str>,
        create_missing_projects: bool,
        default_project_id: Option<String>,
        default_area_id: Option<String>,
        default_section_id: Option<String>,
        tag_names: Vec<String>,
    ) -> DomainResult<Task> {
        self.with_immediate_tx(|| {
            let project_id = match project_path {
                Some(path) => self.resolve_project_path(path, create_missing_projects)?,
                None => default_project_id.clone(),
            };
            let section_id = match (&project_id, section_name) {
                (Some(pid), Some(sec)) => {
                    self.resolve_section_by_name(pid, sec, create_missing_projects)?
                }
                (Some(pid), None) if default_project_id.as_deref() == Some(pid.as_str()) => {
                    default_section_id
                }
                _ => None,
            };
            let area_id = if project_id.is_some() {
                None
            } else {
                default_area_id
            };
            self.create_task(CreateTaskInput {
                title,
                priority,
                schedule_state,
                planned_date,
                time_block,
                deadline,
                recurrence,
                area_id,
                project_id,
                section_id,
                tag_names,
                ..Default::default()
            })
        })
    }

    /// Resolves a `#Project` or `#Parent/Child` path using Unicode case-insensitive matching.
    pub fn resolve_project_path(
        &self,
        path: &[String],
        create_missing: bool,
    ) -> DomainResult<Option<String>> {
        if path.is_empty() {
            return Ok(None);
        }
        let projects = self.list_projects(false)?;
        let first_name = path[0].trim();
        let first_lower = first_name.to_lowercase();

        // When only a single segment is provided, check top-level first and then child projects
        // BEFORE deciding to create a new top-level project.
        let top = projects
            .iter()
            .find(|p| p.parent_project_id.is_none() && p.name.to_lowercase() == first_lower)
            .cloned();

        if path.len() == 1 {
            if let Some(t) = top {
                return Ok(Some(t.id));
            }
            if let Some(child) = projects
                .iter()
                .find(|p| p.name.to_lowercase() == first_lower)
            {
                return Ok(Some(child.id.clone()));
            }
            if create_missing {
                let created = self.create_project(CreateProjectInput {
                    name: first_name.to_string(),
                    ..Default::default()
                })?;
                return Ok(Some(created.id));
            }
            return Ok(None);
        }

        let top = match top {
            Some(p) => p,
            None if create_missing => self.create_project(CreateProjectInput {
                name: first_name.to_string(),
                ..Default::default()
            })?,
            None => return Ok(None),
        };

        let child_name = path[1].trim();
        let child_lower = child_name.to_lowercase();
        let child = projects.iter().find(|p| {
            p.parent_project_id.as_deref() == Some(top.id.as_str())
                && p.name.to_lowercase() == child_lower
        });

        match child {
            Some(c) => Ok(Some(c.id.clone())),
            None if create_missing => {
                let created = self.create_project(CreateProjectInput {
                    name: child_name.to_string(),
                    parent_project_id: Some(top.id),
                    ..Default::default()
                })?;
                Ok(Some(created.id))
            }
            None => Ok(Some(top.id)),
        }
    }

    pub fn resolve_section_by_name(
        &self,
        project_id: &str,
        section_name: &str,
        create_missing: bool,
    ) -> DomainResult<Option<String>> {
        let sections = self.list_sections(Some(project_id))?;
        let trimmed = section_name.trim();
        let lower = trimmed.to_lowercase();
        if let Some(sec) = sections.iter().find(|s| s.name.to_lowercase() == lower) {
            return Ok(Some(sec.id.clone()));
        }
        if create_missing && !trimmed.is_empty() {
            let created = self.create_section(project_id, trimmed)?;
            return Ok(Some(created.id));
        }
        Ok(None)
    }

    // -------------------------------------------------------------------------
    // Internal helpers
    // -------------------------------------------------------------------------

    fn validate_task_container(
        &self,
        area_id: &Option<String>,
        project_id: &Option<String>,
        section_id: &Option<String>,
    ) -> DomainResult<()> {
        if let Some(aid) = area_id {
            let exists: Option<String> = self
                .conn
                .query_row(
                    "SELECT id FROM areas WHERE id = ?1 AND deleted_at IS NULL",
                    params![aid],
                    |r| r.get(0),
                )
                .optional()?;
            if exists.is_none() {
                return Err(DomainError::NotFound(format!("Área {aid}")));
            }
        }
        if let Some(pid) = project_id {
            let exists: Option<String> = self
                .conn
                .query_row(
                    "SELECT id FROM projects WHERE id = ?1 AND deleted_at IS NULL",
                    params![pid],
                    |r| r.get(0),
                )
                .optional()?;
            if exists.is_none() {
                return Err(DomainError::NotFound(format!("Projeto {pid}")));
            }
        }
        if let Some(sid) = section_id {
            let sec_pid: Option<String> = self
                .conn
                .query_row(
                    "SELECT project_id FROM sections WHERE id = ?1 AND deleted_at IS NULL",
                    params![sid],
                    |r| r.get(0),
                )
                .optional()?;
            match sec_pid {
                None => return Err(DomainError::NotFound(format!("Seção {sid}"))),
                Some(ref sp) if project_id.as_deref() != Some(sp.as_str()) => {
                    return Err(DomainError::InvalidSectionProject {
                        section_id: sid.clone(),
                    });
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn set_task_tags(&self, task_id: &str, tag_names: &[String]) -> DomainResult<()> {
        self.conn
            .execute("DELETE FROM task_tags WHERE task_id = ?1", params![task_id])?;
        for name in tag_names {
            let trimmed = name.trim().trim_start_matches('@');
            if trimmed.is_empty() {
                continue;
            }
            let tag = self.ensure_tag(trimmed)?;
            self.conn.execute(
                "INSERT OR IGNORE INTO task_tags (task_id, tag_id) VALUES (?1, ?2)",
                params![task_id, tag.id],
            )?;
        }
        Ok(())
    }

    fn query_tasks<P: rusqlite::Params>(
        &self,
        where_and_order: &str,
        params: P,
    ) -> DomainResult<Vec<Task>> {
        let sql = format!(
            "SELECT id, title, notes, status, priority, schedule_state, planned_date,
                    time_block_start, time_block_duration, deadline, recurrence_json,
                    area_id, project_id, section_id, position, created_at, updated_at,
                    completed_at, deleted_at
             FROM tasks {where_and_order}"
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let mut tasks = stmt
            .query_map(params, row_to_task_base)?
            .collect::<Result<Vec<_>, _>>()?;
        self.hydrate_tasks(&mut tasks)?;
        Ok(tasks)
    }

    /// Batch-hydrates tags and active checklist items in chunks of 500 to avoid SQLite variable limits.
    fn hydrate_tasks(&self, tasks: &mut [Task]) -> DomainResult<()> {
        if tasks.is_empty() {
            return Ok(());
        }

        let mut tags_by_task: HashMap<String, Vec<Tag>> = HashMap::new();
        let mut cl_by_task: HashMap<String, Vec<ChecklistItem>> = HashMap::new();

        for chunk in tasks.chunks(500) {
            let placeholders: String = (1..=chunk.len())
                .map(|i| format!("?{i}"))
                .collect::<Vec<_>>()
                .join(",");
            let id_refs: Vec<&dyn rusqlite::ToSql> =
                chunk.iter().map(|t| &t.id as &dyn rusqlite::ToSql).collect();

            {
                let sql = format!(
                    "SELECT tt.task_id, t.id, t.name, t.color
                     FROM task_tags tt
                     JOIN tags t ON t.id = tt.tag_id
                     WHERE tt.task_id IN ({placeholders})
                     ORDER BY t.name COLLATE NOCASE ASC"
                );
                let mut stmt = self.conn.prepare(&sql)?;
                let rows =
                    stmt.query_map(rusqlite::params_from_iter(id_refs.iter().copied()), |row| {
                        Ok((
                            row.get::<_, String>(0)?,
                            Tag {
                                id: row.get(1)?,
                                name: row.get(2)?,
                                color: row.get(3)?,
                            },
                        ))
                    })?;
                for row in rows {
                    let (tid, tag) = row?;
                    tags_by_task.entry(tid).or_default().push(tag);
                }
            }

            {
                let sql = format!(
                    "SELECT task_id, id, title, completed, position
                     FROM checklist_items
                     WHERE deleted_at IS NULL AND task_id IN ({placeholders})
                     ORDER BY position ASC"
                );
                let mut stmt = self.conn.prepare(&sql)?;
                let rows =
                    stmt.query_map(rusqlite::params_from_iter(id_refs.iter().copied()), |row| {
                        let task_id: String = row.get(0)?;
                        Ok((
                            task_id.clone(),
                            ChecklistItem {
                                id: row.get(1)?,
                                task_id,
                                title: row.get(2)?,
                                completed: row.get::<_, i64>(3)? != 0,
                                position: row.get(4)?,
                            },
                        ))
                    })?;
                for row in rows {
                    let (tid, item) = row?;
                    cl_by_task.entry(tid).or_default().push(item);
                }
            }
        }

        for task in tasks {
            if let Some(t) = tags_by_task.remove(&task.id) {
                task.tags = t;
            }
            if let Some(c) = cl_by_task.remove(&task.id) {
                task.checklist = c;
            }
        }
        Ok(())
    }

    pub(crate) fn next_position(&self, table: &str) -> DomainResult<i64> {
        let sql = format!("SELECT COALESCE(MAX(position), -1) + 1 FROM {table}");
        let pos: i64 = self.conn.query_row(&sql, [], |r| r.get(0))?;
        Ok(pos)
    }
}

fn parse_dt(s: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(s)
        .map(|d| d.with_timezone(&Utc))
        .unwrap_or_else(|_| DateTime::UNIX_EPOCH)
}

fn parse_opt_dt(s: Option<String>) -> Option<DateTime<Utc>> {
    s.as_deref().map(parse_dt)
}

fn parse_opt_date(s: Option<String>) -> Option<NaiveDate> {
    s.and_then(|v| NaiveDate::parse_from_str(&v, "%Y-%m-%d").ok())
}

fn row_to_area(row: &Row<'_>) -> rusqlite::Result<Area> {
    Ok(Area {
        id: row.get(0)?,
        name: row.get(1)?,
        position: row.get(2)?,
        created_at: parse_dt(&row.get::<_, String>(3)?),
        updated_at: parse_dt(&row.get::<_, String>(4)?),
        deleted_at: parse_opt_dt(row.get(5)?),
    })
}

fn row_to_project(row: &Row<'_>) -> rusqlite::Result<Project> {
    Ok(Project {
        id: row.get(0)?,
        name: row.get(1)?,
        notes: row.get(2)?,
        area_id: row.get(3)?,
        parent_project_id: row.get(4)?,
        deadline: parse_opt_date(row.get(5)?),
        status: ProjectStatus::from_db(&row.get::<_, String>(6)?),
        position: row.get(7)?,
        progress_done: 0,
        progress_total: 0,
        created_at: parse_dt(&row.get::<_, String>(8)?),
        updated_at: parse_dt(&row.get::<_, String>(9)?),
        completed_at: parse_opt_dt(row.get(10)?),
        deleted_at: parse_opt_dt(row.get(11)?),
    })
}

fn row_to_section(row: &Row<'_>) -> rusqlite::Result<Section> {
    Ok(Section {
        id: row.get(0)?,
        project_id: row.get(1)?,
        name: row.get(2)?,
        position: row.get(3)?,
        created_at: parse_dt(&row.get::<_, String>(4)?),
        updated_at: parse_dt(&row.get::<_, String>(5)?),
        deleted_at: parse_opt_dt(row.get(6)?),
    })
}

fn row_to_task_base(row: &Row<'_>) -> rusqlite::Result<Task> {
    let tb_start: Option<i64> = row.get(7)?;
    let tb_dur: Option<i64> = row.get(8)?;
    let time_block = match (tb_start, tb_dur) {
        (Some(s), Some(d)) => Some(TimeBlock {
            start_minute: s as u16,
            duration_minutes: d as u16,
        }),
        _ => None,
    };
    let recurrence_json: Option<String> = row.get(10)?;
    let recurrence: Option<RecurrenceRule> = recurrence_json
        .as_deref()
        .and_then(|j| serde_json::from_str(j).ok());

    Ok(Task {
        id: row.get(0)?,
        title: row.get(1)?,
        notes: row.get(2)?,
        status: TaskStatus::from_db(&row.get::<_, String>(3)?),
        priority: Priority::from_db(&row.get::<_, String>(4)?),
        schedule_state: ScheduleState::from_db(&row.get::<_, String>(5)?),
        planned_date: parse_opt_date(row.get(6)?),
        time_block,
        deadline: parse_opt_date(row.get(9)?),
        recurrence,
        area_id: row.get(11)?,
        project_id: row.get(12)?,
        section_id: row.get(13)?,
        position: row.get(14)?,
        tags: Vec::new(),
        checklist: Vec::new(),
        created_at: parse_dt(&row.get::<_, String>(15)?),
        updated_at: parse_dt(&row.get::<_, String>(16)?),
        completed_at: parse_opt_dt(row.get(17)?),
        deleted_at: parse_opt_dt(row.get(18)?),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enforces_max_one_level_of_subproject_including_trash_restore() {
        let store = TaskStore::open_in_memory().unwrap();
        let p_a = store
            .create_project(CreateProjectInput {
                name: "A".into(),
                ..Default::default()
            })
            .unwrap();
        let p_b = store
            .create_project(CreateProjectInput {
                name: "B".into(),
                ..Default::default()
            })
            .unwrap();
        let p_c = store
            .create_project(CreateProjectInput {
                name: "C".into(),
                parent_project_id: Some(p_a.id.clone()),
                ..Default::default()
            })
            .unwrap();

        // Trash C, then attempt to nest A under B -> must be rejected because C still references A!
        store.soft_delete_project(&p_c.id).unwrap();
        let nested = store.update_project(
            &p_a.id,
            UpdateProjectInput {
                parent_project_id: Some(Some(p_b.id.clone())),
                ..Default::default()
            },
        );
        assert!(matches!(nested, Err(DomainError::MaxProjectDepthExceeded)));
    }

    #[test]
    fn complete_task_is_idempotent_for_recurring_tasks() {
        let store = TaskStore::open_in_memory().unwrap();
        let today = NaiveDate::from_ymd_opt(2026, 11, 30).unwrap();
        let task = store
            .create_task(CreateTaskInput {
                title: "Relatório semanal".into(),
                planned_date: Some(today),
                recurrence: Some(RecurrenceRule::IntervalDays { days: 7 }),
                ..Default::default()
            })
            .unwrap();

        let first = store.complete_task(&task.id, today).unwrap();
        assert!(first.next_occurrence.is_some());

        // Calling complete_task a second time must NOT spawn a duplicate occurrence!
        let second = store.complete_task(&task.id, today).unwrap();
        assert!(second.next_occurrence.is_none());
        assert_eq!(store.list_upcoming(today).unwrap().len(), 1);

        // Even reopen -> complete again must NOT duplicate the still-alive successor!
        store.reopen_task(&task.id).unwrap();
        let third = store.complete_task(&task.id, today).unwrap();
        assert!(third.next_occurrence.is_none());
        assert_eq!(store.list_upcoming(today).unwrap().len(), 1);
    }

    #[test]
    fn restore_single_project_from_deleted_area_keeps_sibling_tasks_in_trash() {
        let store = TaskStore::open_in_memory().unwrap();
        let area = store.create_area("Acadêmico").unwrap();
        let p1 = store
            .create_project(CreateProjectInput {
                name: "P1".into(),
                area_id: Some(area.id.clone()),
                ..Default::default()
            })
            .unwrap();
        let p2 = store
            .create_project(CreateProjectInput {
                name: "P2".into(),
                area_id: Some(area.id.clone()),
                ..Default::default()
            })
            .unwrap();

        let _t1 = store
            .create_task(CreateTaskInput {
                title: "T1".into(),
                project_id: Some(p1.id.clone()),
                ..Default::default()
            })
            .unwrap();
        let _t2 = store
            .create_task(CreateTaskInput {
                title: "T2".into(),
                project_id: Some(p2.id.clone()),
                ..Default::default()
            })
            .unwrap();
        let _ta = store
            .create_task(CreateTaskInput {
                title: "TA".into(),
                area_id: Some(area.id.clone()),
                ..Default::default()
            })
            .unwrap();

        store.soft_delete_area(&area.id).unwrap();
        store.restore_project(&p1.id).unwrap();

        // P1 and T1 are restored; P2, T2, and TA MUST remain in Trash (not limbo)!
        let trash = store.list_trash().unwrap();
        assert_eq!(trash.projects.len(), 1);
        assert_eq!(trash.projects[0].id, p2.id);
        assert_eq!(trash.tasks.len(), 2);

        // Emptying trash must permanently delete T2 & TA, leaving ONLY T1 in Anytime!
        store.empty_trash().unwrap();
        let active = store.list_anytime().unwrap();
        assert_eq!(active.len(), 1);
        assert_eq!(active[0].title, "T1");
    }

    #[test]
    fn soft_delete_project_cascades_and_restores_atomically() {
        let store = TaskStore::open_in_memory().unwrap();
        let today = NaiveDate::from_ymd_opt(2026, 11, 30).unwrap();
        let proj = store
            .create_project(CreateProjectInput {
                name: "Mestrado".into(),
                ..Default::default()
            })
            .unwrap();
        let child = store
            .create_project(CreateProjectInput {
                name: "Cálculo".into(),
                parent_project_id: Some(proj.id.clone()),
                ..Default::default()
            })
            .unwrap();
        store
            .create_task(CreateTaskInput {
                title: "Estudar prova".into(),
                project_id: Some(child.id.clone()),
                planned_date: Some(today),
                ..Default::default()
            })
            .unwrap();

        store.soft_delete_project(&proj.id).unwrap();
        assert!(store.get_today(today).unwrap().today_tasks.is_empty());
        assert!(store.list_projects(false).unwrap().is_empty());

        store.restore_project(&proj.id).unwrap();
        assert_eq!(store.get_today(today).unwrap().today_tasks.len(), 1);
        assert_eq!(store.list_projects(false).unwrap().len(), 2);
    }

    #[test]
    fn unicode_case_insensitive_project_and_tag_resolution() {
        let store = TaskStore::open_in_memory().unwrap();
        let p1 = store
            .resolve_project_path(&["Ética".into()], true)
            .unwrap()
            .unwrap();
        let p2 = store
            .resolve_project_path(&["ética".into()], true)
            .unwrap()
            .unwrap();
        assert_eq!(p1, p2);
        assert_eq!(store.list_projects(false).unwrap().len(), 1);

        let t1 = store.ensure_tag("Água").unwrap();
        let t2 = store.ensure_tag("água").unwrap();
        assert_eq!(t1.id, t2.id);
    }

    #[test]
    fn rejects_scheduled_without_planned_date() {
        let store = TaskStore::open_in_memory().unwrap();
        let res = store.create_task(CreateTaskInput {
            title: "Sem data".into(),
            schedule_state: Some(ScheduleState::Scheduled),
            planned_date: None,
            ..Default::default()
        });
        assert!(res.is_err());
    }

    #[test]
    fn aggregates_parent_project_progress_from_children() {
        let store = TaskStore::open_in_memory().unwrap();
        let mestrado = store
            .create_project(CreateProjectInput {
                name: "Mestrado".into(),
                ..Default::default()
            })
            .unwrap();
        let materia = store
            .create_project(CreateProjectInput {
                name: "Cálculo".into(),
                parent_project_id: Some(mestrado.id.clone()),
                ..Default::default()
            })
            .unwrap();

        let t1 = store
            .create_task(CreateTaskInput {
                title: "Lista 1".into(),
                project_id: Some(materia.id),
                ..Default::default()
            })
            .unwrap();
        let _t2 = store
            .create_task(CreateTaskInput {
                title: "Dissertação".into(),
                project_id: Some(mestrado.id.clone()),
                ..Default::default()
            })
            .unwrap();

        let today = NaiveDate::from_ymd_opt(2026, 11, 30).unwrap();
        store.complete_task(&t1.id, today).unwrap();

        let refreshed = store.get_project(&mestrado.id).unwrap();
        assert_eq!(refreshed.progress_done, 1);
        assert_eq!(refreshed.progress_total, 2);
    }
}
