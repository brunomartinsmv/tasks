use std::collections::HashMap;
use std::path::Path;

use chrono::{DateTime, Duration, Local, NaiveDate, Utc};
use rusqlite::{Connection, OptionalExtension, Row, params};
use uuid::Uuid;

use crate::db;
use crate::error::{DomainError, DomainResult};
use crate::model::{
    Area, CheckinStatus, ChecklistItem, CompleteTaskResult, CreateProjectInput, CreateTaskInput,
    EisenhowerMatrix, Priority, Project, ProjectCompletion, ProjectScheduleState, ProjectStatus,
    RecurrenceRule, ScheduleState, Section, SidebarCounts, StructureSummary, Tag, Task, TaskStatus,
    TimeBlock, TodayView, TrashBundle, UpdateProjectInput, UpdateTaskInput,
};
use crate::recurrence::next_occurrence_date;

const ACTIVE_CONTAINER_FILTER: &str = "
  AND (project_id IS NULL OR project_id IN (SELECT id FROM projects WHERE deleted_at IS NULL))
  AND (area_id IS NULL OR area_id IN (SELECT id FROM areas WHERE deleted_at IS NULL))
";

const NON_SOMEDAY_PROJECT_FILTER: &str = "
  AND (project_id IS NULL OR project_id IN (SELECT id FROM projects WHERE deleted_at IS NULL AND schedule_state != 'someday'))
";

struct TxGuard<'a> {
    conn: &'a Connection,
    savepoint: Option<String>,
    active: bool,
}

impl<'a> TxGuard<'a> {
    fn begin(conn: &'a Connection) -> DomainResult<Self> {
        if !conn.is_autocommit() {
            let sp = format!("sp_{}", Uuid::new_v4().simple());
            conn.execute_batch(&format!("SAVEPOINT {sp};"))?;
            Ok(Self {
                conn,
                savepoint: Some(sp),
                active: true,
            })
        } else {
            conn.execute_batch("BEGIN IMMEDIATE;")?;
            Ok(Self {
                conn,
                savepoint: None,
                active: true,
            })
        }
    }

    fn commit(mut self) -> DomainResult<()> {
        if let Some(ref sp) = self.savepoint {
            self.conn.execute_batch(&format!("RELEASE SAVEPOINT {sp};"))?;
        } else {
            self.conn.execute_batch("COMMIT;")?;
        }
        self.active = false;
        Ok(())
    }
}

impl Drop for TxGuard<'_> {
    fn drop(&mut self) {
        if !self.active {
            return;
        }
        if let Some(ref sp) = self.savepoint {
            let _ = self
                .conn
                .execute_batch(&format!("ROLLBACK TO SAVEPOINT {sp}; RELEASE SAVEPOINT {sp};"));
        } else {
            let _ = self.conn.execute_batch("ROLLBACK;");
        }
        self.active = false;
    }
}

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

    /// Executes `f` inside an unwind-safe atomic SQLite `BEGIN IMMEDIATE` transaction (or `SAVEPOINT` if nested).
    pub(crate) fn with_immediate_tx<T, F>(&self, f: F) -> DomainResult<T>
    where
        F: FnOnce() -> DomainResult<T>,
    {
        let guard = TxGuard::begin(&self.conn)?;
        let val = f()?;
        guard.commit()?;
        Ok(val)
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
            let changed = self.conn.execute(
                "DELETE FROM areas WHERE id = ?1 AND deleted_at IS NOT NULL",
                params![id],
            )?;
            if changed == 0 {
                return Err(DomainError::Conflict(format!(
                    "Área {id} não está na Lixeira (pode ter sido restaurada)"
                )));
            }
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
        let schedule_state = input.schedule_state.unwrap_or_default();

        self.with_immediate_tx(|| {
            let (area_id, parent_project_id) =
                self.validate_project_parent(None, input.area_id, input.parent_project_id)?;
            let position = self.next_position("projects")?;
            self.conn.execute(
                "INSERT INTO projects (id, name, notes, area_id, parent_project_id, deadline, status, schedule_state, position, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'active', ?7, ?8, ?9, ?10)",
                params![
                    id,
                    name,
                    input.notes,
                    area_id,
                    parent_project_id,
                    input.deadline.map(|d| d.format("%Y-%m-%d").to_string()),
                    schedule_state.as_str(),
                    position,
                    now.to_rfc3339(),
                    now.to_rfc3339(),
                ],
            )?;
            if !input.tag_names.is_empty() {
                self.set_entity_tags("project_tags", "project_id", &id, &input.tag_names)?;
            }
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
            let schedule_state = input.schedule_state.unwrap_or(existing.schedule_state);

            let area_changed = input.area_id.is_some();
            let parent_changed = input.parent_project_id.is_some();
            let mut next_area = input.area_id.unwrap_or(existing.area_id.clone());
            let mut next_parent = input
                .parent_project_id
                .unwrap_or(existing.parent_project_id.clone());
            if area_changed && next_area.is_some() && !parent_changed {
                next_parent = None;
            } else if parent_changed && next_parent.is_some() && !area_changed {
                next_area = None;
            }

            let (area_id, parent_project_id) = if area_changed || parent_changed {
                self.validate_project_parent(Some(id), next_area, next_parent)?
            } else {
                (existing.area_id, existing.parent_project_id)
            };

            let now = Utc::now();
            self.conn.execute(
                "UPDATE projects
                 SET name = ?1, notes = ?2, area_id = ?3, parent_project_id = ?4, deadline = ?5, schedule_state = ?6, updated_at = ?7
                 WHERE id = ?8",
                params![
                    name,
                    notes,
                    area_id,
                    parent_project_id,
                    deadline.map(|d| d.format("%Y-%m-%d").to_string()),
                    schedule_state.as_str(),
                    now.to_rfc3339(),
                    id,
                ],
            )?;
            if let Some(ref tag_names) = input.tag_names {
                self.set_entity_tags("project_tags", "project_id", id, tag_names)?;
            }
            self.bump_revision()?;
            Ok(())
        })?;
        self.get_project(id)
    }

    pub fn complete_project(&self, id: &str, complete_children: bool) -> DomainResult<Project> {
        self.complete_project_at(id, complete_children, Local::now().date_naive())
    }

    pub fn complete_project_at(
        &self,
        id: &str,
        complete_children: bool,
        today: NaiveDate,
    ) -> DomainResult<Project> {
        Ok(self
            .complete_project_cascade_at(id, complete_children, today)?
            .project)
    }

    pub fn complete_project_cascade_at(
        &self,
        id: &str,
        complete_children: bool,
        today: NaiveDate,
    ) -> DomainResult<ProjectCompletion> {
        let mut completed_project_ids = Vec::new();
        let mut completed_task_ids = Vec::new();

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
                let child_ids: Vec<String> = {
                    let mut stmt = self.conn.prepare(
                        "SELECT id FROM projects
                         WHERE parent_project_id = ?1 AND deleted_at IS NULL AND status = 'active'",
                    )?;
                    stmt.query_map(params![id], |r| r.get(0))?
                        .collect::<Result<Vec<String>, _>>()?
                };
                if !child_ids.is_empty() {
                    self.conn.execute(
                        "UPDATE projects SET status = 'completed', completed_at = ?1, updated_at = ?1
                         WHERE parent_project_id = ?2 AND deleted_at IS NULL AND status = 'active'",
                        params![now, id],
                    )?;
                    completed_project_ids = child_ids;
                }

                // Complete open tasks one by one inside the transaction so recurring tasks keep their
                // series alive as detached occurrences (preserving the finished project's area if any).
                let open_task_ids: Vec<String> = {
                    let mut stmt = self.conn.prepare(
                        "SELECT id FROM tasks
                         WHERE deleted_at IS NULL AND status = 'open'
                           AND (project_id = ?1 OR project_id IN (
                               SELECT id FROM projects WHERE parent_project_id = ?1 AND deleted_at IS NULL
                           ))",
                    )?;
                    stmt.query_map(params![id], |r| r.get(0))?
                        .collect::<Result<Vec<String>, _>>()?
                };
                let fallback_area = proj.area_id.clone();
                for tid in open_task_ids {
                    self.complete_task_inner(&tid, today, true, fallback_area.clone())?;
                    completed_task_ids.push(tid);
                }
            }

            if changed == 1 {
                self.bump_revision()?;
            }
            Ok(())
        })?;

        Ok(ProjectCompletion {
            project: self.get_project(id)?,
            completed_project_ids,
            completed_task_ids,
        })
    }

    pub fn reopen_project(&self, id: &str) -> DomainResult<Project> {
        self.with_immediate_tx(|| {
            let now = Utc::now().to_rfc3339();
            let changed = self.conn.execute(
                "UPDATE projects SET status = 'active', completed_at = NULL, updated_at = ?1
                 WHERE id = ?2 AND deleted_at IS NULL",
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

    pub fn undo_project_completion(
        &self,
        id: &str,
        project_ids: &[String],
        task_ids: &[String],
    ) -> DomainResult<Project> {
        self.with_immediate_tx(|| {
            let proj = self.get_project(id)?;
            if proj.deleted_at.is_some() {
                return Err(DomainError::NotFound(format!("Projeto {id}")));
            }

            let now = Utc::now().to_rfc3339();
            let mut changed_projects = self.conn.execute(
                "UPDATE projects SET status = 'active', completed_at = NULL, updated_at = ?1
                 WHERE id = ?2 AND status = 'completed' AND deleted_at IS NULL",
                params![now, id],
            )?;

            for child_id in project_ids {
                changed_projects += self.conn.execute(
                    "UPDATE projects SET status = 'active', completed_at = NULL, updated_at = ?1
                     WHERE id = ?2 AND parent_project_id = ?3
                       AND status = 'completed' AND deleted_at IS NULL",
                    params![now, child_id, id],
                )?;
            }

            for task_id in task_ids {
                let eligible: Option<i64> = self
                    .conn
                    .query_row(
                        "SELECT 1 FROM tasks
                         WHERE id = ?1 AND status = 'completed' AND deleted_at IS NULL
                           AND (project_id = ?2 OR project_id IN (
                               SELECT id FROM projects
                               WHERE parent_project_id = ?2 AND deleted_at IS NULL
                           ))",
                        params![task_id, id],
                        |r| r.get(0),
                    )
                    .optional()?;
                if eligible.is_some() {
                    self.reopen_task(task_id)?;
                }
            }

            if changed_projects > 0 {
                self.bump_revision()?;
            }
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

            let (safe_area, safe_parent) =
                match self.validate_project_parent(Some(id), existing_area, existing_parent) {
                    Ok(pair) => pair,
                    Err(
                        DomainError::NotFound(_)
                        | DomainError::MaxProjectDepthExceeded
                        | DomainError::InvalidInput(_),
                    ) => (None, None),
                    Err(err) => return Err(err),
                };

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
            let changed = self.conn.execute(
                "DELETE FROM projects WHERE id = ?1 AND deleted_at IS NOT NULL",
                params![id],
            )?;
            if changed == 0 {
                return Err(DomainError::Conflict(format!(
                    "Projeto {id} não está na Lixeira (pode ter sido restaurado)"
                )));
            }
            self.bump_revision()?;
            Ok(())
        })
    }

    pub fn get_project(&self, id: &str) -> DomainResult<Project> {
        let mut project = self
            .conn
            .query_row(
                "SELECT id, name, notes, area_id, parent_project_id, deadline, status, schedule_state, position, created_at, updated_at, completed_at, deleted_at
                 FROM projects WHERE id = ?1",
                params![id],
                row_to_project,
            )
            .optional()?
            .ok_or_else(|| DomainError::NotFound(format!("Projeto {id}")))?;

        self.hydrate_projects(std::slice::from_mut(&mut project))?;
        let (done, total) = self.compute_project_progress(&project.id)?;
        project.progress_done = done;
        project.progress_total = total;
        Ok(project)
    }

    pub fn list_projects(&self, include_completed: bool) -> DomainResult<Vec<Project>> {
        let sql = if include_completed {
            "SELECT id, name, notes, area_id, parent_project_id, deadline, status, schedule_state, position, created_at, updated_at, completed_at, deleted_at
             FROM projects
             WHERE deleted_at IS NULL
               AND (area_id IS NULL OR area_id IN (SELECT id FROM areas WHERE deleted_at IS NULL))
               AND (parent_project_id IS NULL OR parent_project_id IN (SELECT id FROM projects WHERE deleted_at IS NULL))
             ORDER BY position ASC, created_at ASC"
        } else {
            "SELECT id, name, notes, area_id, parent_project_id, deadline, status, schedule_state, position, created_at, updated_at, completed_at, deleted_at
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

        self.hydrate_projects(&mut projects)?;
        let progress_map = self.compute_all_project_progress()?;
        for project in &mut projects {
            if let Some(&(done, total)) = progress_map.get(&project.id) {
                project.progress_done = done;
                project.progress_total = total;
            }
        }
        Ok(projects)
    }

    /// Lists finished Projects (most recent first) so they can be reviewed and reopened.
    pub fn list_completed_projects(&self) -> DomainResult<Vec<Project>> {
        let mut projects = self.list_projects(true)?;
        projects.retain(|p| p.status == ProjectStatus::Completed);
        projects.sort_by_key(|p| std::cmp::Reverse(p.completed_at));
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
                "UPDATE sections SET deleted_at = ?1, deleted_batch_id = NULL, updated_at = ?1 WHERE id = ?2 AND deleted_at IS NULL",
                params![now, id],
            )?;
            if changed == 0 {
                return Err(DomainError::NotFound(format!("Seção {id}")));
            }
            // Keep `tasks.section_id` intact while the section is in Trash so restoring the section
            // restores task grouping; permanent purge clears `tasks.section_id` via ON DELETE SET NULL.
            self.bump_revision()?;
            Ok(())
        })
    }

    pub fn restore_section(&self, id: &str) -> DomainResult<Section> {
        self.with_immediate_tx(|| {
            let section = self.get_section(id)?;
            if section.deleted_at.is_none() {
                return Ok(());
            }
            let project = self.get_project(&section.project_id)?;
            if project.deleted_at.is_some() {
                return Err(DomainError::Conflict(
                    "Restaure o Projeto antes de restaurar esta Seção".into(),
                ));
            }
            let now = Utc::now().to_rfc3339();
            self.conn.execute(
                "UPDATE sections SET deleted_at = NULL, deleted_batch_id = NULL, updated_at = ?1 WHERE id = ?2",
                params![now, id],
            )?;
            self.bump_revision()?;
            Ok(())
        })?;
        self.get_section(id)
    }

    pub fn purge_section(&self, id: &str) -> DomainResult<()> {
        self.with_immediate_tx(|| {
            let changed = self.conn.execute(
                "DELETE FROM sections WHERE id = ?1 AND deleted_at IS NOT NULL",
                params![id],
            )?;
            if changed == 0 {
                return Err(DomainError::Conflict(format!(
                    "Seção {id} não está na Lixeira (pode ter sido restaurada)"
                )));
            }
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
                self.set_entity_tags("task_tags", "task_id", &id, &input.tag_names)?;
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
            let mut planned_date = input.planned_date.unwrap_or(existing.planned_date);
            let mut time_block = input.time_block.unwrap_or(existing.time_block);
            if let Some(tb) = time_block {
                tb.validate().map_err(DomainError::InvalidTimeBlock)?;
            }

            let project_changed = input.project_id.is_some();
            let area_changed = input.area_id.is_some();
            let section_changed = input.section_id.is_some();

            let mut project_id = input.project_id.unwrap_or(existing.project_id);
            let mut area_id = input.area_id.unwrap_or(existing.area_id);
            let mut section_id = input.section_id.unwrap_or(existing.section_id);

            if project_changed && project_id.is_some() {
                area_id = None;
                if !section_changed
                    && let Some(ref sid) = section_id
                {
                    let sec = match self.get_section(sid) {
                        Ok(s) => Some(s),
                        Err(DomainError::NotFound(_)) => None,
                        Err(err) => return Err(err),
                    };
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
                        } else if project_id.is_some() || area_id.is_some() {
                            ScheduleState::Anytime
                        } else {
                            ScheduleState::Inbox
                        }
                    } else {
                        existing.schedule_state
                    }
                }
            };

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

            let deadline = input.deadline.unwrap_or(existing.deadline);
            let recurrence = input.recurrence.unwrap_or(existing.recurrence);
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
                self.set_entity_tags("task_tags", "task_id", id, &tag_names)?;
            }

            self.bump_revision()?;
            Ok(())
        })?;
        self.get_task(id)
    }

    /// Idempotent completion: only transitions `open -> completed` and spawns (or restores from Trash) at most one next occurrence.
    pub fn complete_task(
        &self,
        id: &str,
        today: NaiveDate,
    ) -> DomainResult<CompleteTaskResult> {
        let mut next_occurrence = None;

        self.with_immediate_tx(|| {
            next_occurrence = self.complete_task_inner(id, today, false, None)?;
            Ok(())
        })?;

        Ok(CompleteTaskResult {
            completed_task: self.get_task(id)?,
            next_occurrence,
        })
    }

    fn complete_task_inner(
        &self,
        id: &str,
        today: NaiveDate,
        detach_from_project: bool,
        fallback_area_id: Option<String>,
    ) -> DomainResult<Option<Task>> {
        let task = self.get_task(id)?;
        if task.deleted_at.is_some() {
            return Err(DomainError::NotFound(format!("Tarefa {id}")));
        }
        if task.status != TaskStatus::Open {
            return Ok(None);
        }

        let now = Utc::now().to_rfc3339();
        let changed = self.conn.execute(
            "UPDATE tasks SET status = 'completed', completed_at = ?1, updated_at = ?1
             WHERE id = ?2 AND status = 'open' AND deleted_at IS NULL",
            params![now, id],
        )?;

        let mut next_occurrence = None;
        if changed == 1 {
            if let Some(ref rule) = task.recurrence {
                // Guard against `complete -> reopen -> complete` (including when the first successor
                // is sitting in Trash) ever producing two active occurrences for one parent.
                let existing_spawn: Option<String> = self
                    .conn
                    .query_row(
                        "SELECT spawned_next_id FROM tasks WHERE id = ?1",
                        params![id],
                        |r| r.get(0),
                    )
                    .optional()?
                    .flatten();

                let spawn_state: Option<(String, Option<String>)> = match existing_spawn {
                    Some(ref sid) => self
                        .conn
                        .query_row(
                            "SELECT id, deleted_at FROM tasks WHERE id = ?1",
                            params![sid],
                            |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?)),
                        )
                        .optional()?,
                    None => None,
                };

                match spawn_state {
                    Some((_, None)) => {
                        // Successor is already alive; do not duplicate.
                    }
                    Some((sid, Some(_))) => {
                        // Successor is in Trash; restore it instead of spawning a second successor.
                        let mut restored = self.restore_task(&sid)?;
                        if detach_from_project && restored.project_id.is_some() {
                            let next_area = restored.area_id.clone().or(fallback_area_id);
                            restored = self.update_task(
                                &sid,
                                UpdateTaskInput {
                                    project_id: Some(None),
                                    section_id: Some(None),
                                    area_id: Some(next_area),
                                    ..Default::default()
                                },
                            )?;
                        }
                        next_occurrence = Some(restored);
                    }
                    None => {
                        let next_date = next_occurrence_date(rule, task.planned_date, today);
                        let next_deadline = match (task.planned_date, task.deadline) {
                            (Some(p), Some(dl)) => Some(next_date + (dl - p)),
                            (None, Some(dl)) => Some(next_date + (dl - today)),
                            _ => None,
                        };
                        let (next_area, next_project, next_section) = if detach_from_project {
                            (task.area_id.clone().or(fallback_area_id), None, None)
                        } else {
                            let valid_section = match &task.section_id {
                                Some(sid) if self.entity_is_alive("sections", sid)? => {
                                    Some(sid.clone())
                                }
                                _ => None,
                            };
                            (task.area_id.clone(), task.project_id.clone(), valid_section)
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
                            area_id: next_area,
                            project_id: next_project,
                            section_id: next_section,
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
            }
            self.bump_revision()?;
        }

        Ok(next_occurrence)
    }

    /// Reopens a Task. If completing it spawned a recurring occurrence nobody touched yet, that
    /// occurrence goes to the Trash so the series does not end up with two open Tasks.
    pub fn reopen_task(&self, id: &str) -> DomainResult<Task> {
        self.with_immediate_tx(|| {
            let now = Utc::now().to_rfc3339();
            let withdrawn = self.conn.execute(
                "UPDATE tasks SET deleted_at = ?1, deleted_batch_id = NULL, updated_at = ?1
                 WHERE id = (SELECT spawned_next_id FROM tasks
                             WHERE id = ?2 AND status = 'completed' AND deleted_at IS NULL)
                   AND status = 'open' AND deleted_at IS NULL AND updated_at = created_at
                   AND NOT EXISTS (SELECT 1 FROM focus_sessions f WHERE f.task_id = tasks.id)
                   AND NOT EXISTS (SELECT 1 FROM countdowns c WHERE c.task_id = tasks.id)
                   AND NOT EXISTS (SELECT 1 FROM checklist_items i
                                   WHERE i.task_id = tasks.id AND (i.completed = 1 OR i.deleted_at IS NOT NULL))
                   AND (SELECT COUNT(*) FROM checklist_items i WHERE i.task_id = tasks.id)
                     = (SELECT COUNT(*) FROM checklist_items i WHERE i.task_id = ?2 AND i.deleted_at IS NULL)",
                params![now, id],
            )?;
            if withdrawn == 1 {
                // The next completion spawns a fresh occurrence from the Task as it is then.
                self.conn.execute(
                    "UPDATE tasks SET spawned_next_id = NULL WHERE id = ?1",
                    params![id],
                )?;
            }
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
                Some(pid) => self.entity_is_alive("projects", pid)?,
                None => true,
            };
            let area_alive = match &existing.area_id {
                Some(aid) => self.entity_is_alive("areas", aid)?,
                None => true,
            };
            let section_alive = if project_alive {
                match &existing.section_id {
                    Some(sid) => self.entity_is_alive("sections", sid)?,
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
            let changed = self.conn.execute(
                "DELETE FROM tasks WHERE id = ?1 AND deleted_at IS NOT NULL",
                params![id],
            )?;
            if changed == 0 {
                return Err(DomainError::Conflict(format!(
                    "Tarefa {id} não está na Lixeira (pode ter sido restaurada)"
                )));
            }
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

    fn get_checklist_item(&self, item_id: &str) -> DomainResult<ChecklistItem> {
        self.conn
            .query_row(
                "SELECT id, task_id, title, completed, position
                 FROM checklist_items WHERE id = ?1 AND deleted_at IS NULL",
                params![item_id],
                row_to_checklist_item,
            )
            .optional()?
            .ok_or_else(|| DomainError::NotFound(format!("Item de checklist {item_id}")))
    }

    pub fn toggle_checklist_item(&self, item_id: &str) -> DomainResult<ChecklistItem> {
        let mut result = None;
        self.with_immediate_tx(|| {
            let item = self.get_checklist_item(item_id)?;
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

    pub fn restore_checklist_item(&self, item_id: &str) -> DomainResult<ChecklistItem> {
        self.with_immediate_tx(|| {
            let task_id: String = self
                .conn
                .query_row(
                    "SELECT task_id FROM checklist_items WHERE id = ?1 AND deleted_at IS NOT NULL",
                    params![item_id],
                    |r| r.get(0),
                )
                .optional()?
                .ok_or_else(|| DomainError::NotFound(format!("Item de checklist {item_id}")))?;
            let task = self.get_task(&task_id)?;
            if task.deleted_at.is_some() {
                return Err(DomainError::Conflict(
                    "Restaure a Tarefa antes de restaurar este passo de Checklist".into(),
                ));
            }
            self.conn.execute(
                "UPDATE checklist_items SET deleted_at = NULL WHERE id = ?1",
                params![item_id],
            )?;
            self.bump_revision()?;
            Ok(())
        })?;
        self.get_checklist_item(item_id)
    }

    pub fn purge_checklist_item(&self, item_id: &str) -> DomainResult<()> {
        self.with_immediate_tx(|| {
            let changed = self.conn.execute(
                "DELETE FROM checklist_items WHERE id = ?1 AND deleted_at IS NOT NULL",
                params![item_id],
            )?;
            if changed == 0 {
                return Err(DomainError::Conflict(format!(
                    "Item de checklist {item_id} não está na Lixeira (pode ter sido restaurado)"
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

    /// Lists tasks available at any time (strictly `schedule_state = 'anytime'`, excluding Someday projects).
    pub fn list_anytime(&self) -> DomainResult<Vec<Task>> {
        self.query_tasks(
            &format!(
                "WHERE deleted_at IS NULL AND status = 'open' {ACTIVE_CONTAINER_FILTER} {NON_SOMEDAY_PROJECT_FILTER}
                   AND schedule_state = 'anytime'
                 ORDER BY priority ASC, position ASC, created_at DESC"
            ),
            [],
        )
    }

    /// Lists all active open tasks across Inbox, Scheduled, and Anytime (for Focus and Countdown selectors).
    pub fn list_open_tasks(&self) -> DomainResult<Vec<Task>> {
        self.query_tasks(
            &format!(
                "WHERE deleted_at IS NULL AND status = 'open' {ACTIVE_CONTAINER_FILTER} {NON_SOMEDAY_PROJECT_FILTER}
                   AND schedule_state != 'someday'
                 ORDER BY
                   CASE WHEN deadline IS NULL THEN 1 ELSE 0 END ASC,
                   deadline ASC,
                   CASE WHEN planned_date IS NULL THEN 1 ELSE 0 END ASC,
                   planned_date ASC,
                   priority ASC,
                   position ASC"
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
        let placeholders: String = (1..=matching_ids.len())
            .map(|i| format!("?{i}"))
            .collect::<Vec<_>>()
            .join(",");
        let id_refs: Vec<&dyn rusqlite::ToSql> = matching_ids
            .iter()
            .map(|id| id as &dyn rusqlite::ToSql)
            .collect();
        self.query_tasks(
            &format!(
                "WHERE deleted_at IS NULL AND status = 'open' {ACTIVE_CONTAINER_FILTER}
                   AND (
                     id IN (SELECT task_id FROM task_tags WHERE tag_id IN ({placeholders}))
                     OR project_id IN (SELECT project_id FROM project_tags WHERE tag_id IN ({placeholders}))
                   )
                 ORDER BY priority ASC, planned_date ASC, position ASC"
            ),
            rusqlite::params_from_iter(id_refs.iter().copied()),
        )
    }

    pub fn list_tasks_by_view(
        &self,
        view: &str,
        id: Option<&str>,
        include_completed: bool,
        today: NaiveDate,
    ) -> DomainResult<Vec<Task>> {
        match view {
            "inbox" => self.list_inbox(),
            "upcoming" => self.list_upcoming(today),
            "anytime" => self.list_anytime(),
            "open" => self.list_open_tasks(),
            "someday" => self.list_someday(),
            "logbook" => self.list_logbook(100),
            "project" => {
                let pid = id.ok_or_else(|| DomainError::InvalidInput("project_id ausente".into()))?;
                self.list_by_project(pid, include_completed)
            }
            "area" => {
                let aid = id.ok_or_else(|| DomainError::InvalidInput("area_id ausente".into()))?;
                self.list_by_area(aid)
            }
            "tag" => {
                let tag = id.ok_or_else(|| DomainError::InvalidInput("tag ausente".into()))?;
                self.list_by_tag(tag)
            }
            "search" => self.search_tasks(id.unwrap_or_default()),
            other => Err(DomainError::InvalidInput(format!(
                "Visão desconhecida: {other}"
            ))),
        }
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
                "WHERE deleted_at IS NULL AND status = 'open' {ACTIVE_CONTAINER_FILTER} {NON_SOMEDAY_PROJECT_FILTER}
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
            "SELECT id, name, notes, area_id, parent_project_id, deadline, status, schedule_state, position, created_at, updated_at, completed_at, deleted_at
             FROM projects WHERE deleted_at IS NOT NULL ORDER BY deleted_at DESC",
        )?;
        let mut projects = stmt_p
            .query_map([], row_to_project)?
            .collect::<Result<Vec<_>, _>>()?;
        self.hydrate_projects(&mut projects)?;

        let mut stmt_a = self.conn.prepare(
            "SELECT id, name, position, created_at, updated_at, deleted_at
             FROM areas WHERE deleted_at IS NOT NULL ORDER BY deleted_at DESC",
        )?;
        let areas = stmt_a
            .query_map([], row_to_area)?
            .collect::<Result<Vec<_>, _>>()?;

        let mut stmt_s = self.conn.prepare(
            "SELECT id, project_id, name, position, created_at, updated_at, deleted_at
             FROM sections WHERE deleted_at IS NOT NULL ORDER BY deleted_at DESC",
        )?;
        let sections = stmt_s
            .query_map([], row_to_section)?
            .collect::<Result<Vec<_>, _>>()?;

        let mut stmt_cl = self.conn.prepare(
            "SELECT id, task_id, title, completed, position
             FROM checklist_items WHERE deleted_at IS NOT NULL ORDER BY deleted_at DESC",
        )?;
        let checklist_items = stmt_cl
            .query_map([], row_to_checklist_item)?
            .collect::<Result<Vec<_>, _>>()?;

        let habits = self.list_deleted_habits()?;
        let habit_checkins = self.list_deleted_habit_checkins()?;
        let countdowns = self.list_deleted_countdowns()?;

        Ok(TrashBundle {
            tasks,
            projects,
            areas,
            sections,
            checklist_items,
            habits,
            habit_checkins,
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
            &format!("SELECT COUNT(*) FROM tasks WHERE deleted_at IS NULL AND status = 'open' {ACTIVE_CONTAINER_FILTER} {NON_SOMEDAY_PROJECT_FILTER} AND schedule_state = 'anytime'"),
            [],
            |r| r.get(0),
        )?;
        let someday_tasks: i64 = self.conn.query_row(
            &format!("SELECT COUNT(*) FROM tasks WHERE deleted_at IS NULL AND status = 'open' {ACTIVE_CONTAINER_FILTER} AND schedule_state = 'someday'"),
            [],
            |r| r.get(0),
        )?;
        let someday_projects: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM projects WHERE deleted_at IS NULL AND status = 'active' AND schedule_state = 'someday'",
            [],
            |r| r.get(0),
        )?;
        let someday = someday_tasks + someday_projects;
        let eisenhower_open: i64 = self.conn.query_row(
            &format!("SELECT COUNT(*) FROM tasks WHERE deleted_at IS NULL AND status = 'open' {ACTIVE_CONTAINER_FILTER} {NON_SOMEDAY_PROJECT_FILTER} AND schedule_state != 'someday'"),
            [],
            |r| r.get(0),
        )?;
        let trash: i64 = self.conn.query_row(
            "SELECT
                (SELECT COUNT(*) FROM tasks WHERE deleted_at IS NOT NULL) +
                (SELECT COUNT(*) FROM projects WHERE deleted_at IS NOT NULL) +
                (SELECT COUNT(*) FROM areas WHERE deleted_at IS NOT NULL) +
                (SELECT COUNT(*) FROM sections WHERE deleted_at IS NOT NULL) +
                (SELECT COUNT(*) FROM checklist_items WHERE deleted_at IS NOT NULL) +
                (SELECT COUNT(*) FROM habits WHERE deleted_at IS NOT NULL) +
                (SELECT COUNT(*) FROM habit_checkins WHERE deleted_at IS NOT NULL) +
                (SELECT COUNT(*) FROM countdowns WHERE deleted_at IS NOT NULL)",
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
            trash: trash as usize,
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
                Some(path) if !path.is_empty() => {
                    match self.resolve_project_path(path, create_missing_projects)? {
                        Some(pid) => Some(pid),
                        None => {
                            return Err(DomainError::NotFound(format!(
                                "Projeto '#{}' não encontrado (ative a criação de projetos para criá-lo)",
                                path.join("/")
                            )));
                        }
                    }
                }
                _ => default_project_id.clone(),
            };
            let section_id = match (&project_id, section_name) {
                (Some(pid), Some(sec)) => {
                    match self.resolve_section_by_name(pid, sec, create_missing_projects)? {
                        Some(sid) => Some(sid),
                        None => {
                            return Err(DomainError::NotFound(format!(
                                "Seção '/{sec}' não encontrada no projeto (ative a criação de projetos/seções para criá-la)"
                            )));
                        }
                    }
                }
                (None, Some(sec)) => {
                    return Err(DomainError::InvalidInput(format!(
                        "Seção '/{sec}' exige um Projeto selecionado ou informado com #Projeto"
                    )));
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
            None => Ok(None),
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

    pub(crate) fn entity_is_alive(&self, table: &str, id: &str) -> DomainResult<bool> {
        let sql = format!("SELECT deleted_at FROM {table} WHERE id = ?1");
        let row: Option<Option<String>> = self
            .conn
            .query_row(&sql, params![id], |r| r.get(0))
            .optional()?;
        Ok(matches!(row, Some(None)))
    }

    fn set_entity_tags(
        &self,
        table: &str,
        fk_col: &str,
        entity_id: &str,
        tag_names: &[String],
    ) -> DomainResult<()> {
        self.conn.execute(
            &format!("DELETE FROM {table} WHERE {fk_col} = ?1"),
            params![entity_id],
        )?;
        let insert_sql =
            format!("INSERT OR IGNORE INTO {table} ({fk_col}, tag_id) VALUES (?1, ?2)");
        for name in tag_names {
            let trimmed = name.trim().trim_start_matches('@');
            if trimmed.is_empty() {
                continue;
            }
            let tag = self.ensure_tag(trimmed)?;
            self.conn.execute(&insert_sql, params![entity_id, tag.id])?;
        }
        Ok(())
    }

    fn load_tags_by_entity(
        &self,
        table: &str,
        fk_col: &str,
        ids: &[&str],
    ) -> DomainResult<HashMap<String, Vec<Tag>>> {
        let mut map: HashMap<String, Vec<Tag>> = HashMap::new();
        for chunk in ids.chunks(500) {
            let placeholders: String = (1..=chunk.len())
                .map(|i| format!("?{i}"))
                .collect::<Vec<_>>()
                .join(",");
            let id_refs: Vec<&dyn rusqlite::ToSql> =
                chunk.iter().map(|id| id as &dyn rusqlite::ToSql).collect();
            let sql = format!(
                "SELECT jt.{fk_col}, t.id, t.name, t.color
                 FROM {table} jt
                 JOIN tags t ON t.id = jt.tag_id
                 WHERE jt.{fk_col} IN ({placeholders})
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
                let (eid, tag) = row?;
                map.entry(eid).or_default().push(tag);
            }
        }
        Ok(map)
    }

    fn hydrate_projects(&self, projects: &mut [Project]) -> DomainResult<()> {
        if projects.is_empty() {
            return Ok(());
        }
        let ids: Vec<&str> = projects.iter().map(|p| p.id.as_str()).collect();
        let mut tags_by_project = self.load_tags_by_entity("project_tags", "project_id", &ids)?;
        for proj in projects {
            if let Some(t) = tags_by_project.remove(&proj.id) {
                proj.tags = t;
            }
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

        let ids: Vec<&str> = tasks.iter().map(|t| t.id.as_str()).collect();
        let mut tags_by_task = self.load_tags_by_entity("task_tags", "task_id", &ids)?;
        let mut cl_by_task: HashMap<String, Vec<ChecklistItem>> = HashMap::new();

        for chunk in ids.chunks(500) {
            let placeholders: String = (1..=chunk.len())
                .map(|i| format!("?{i}"))
                .collect::<Vec<_>>()
                .join(",");
            let id_refs: Vec<&dyn rusqlite::ToSql> =
                chunk.iter().map(|id| id as &dyn rusqlite::ToSql).collect();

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

pub(crate) fn parse_dt(s: &str, col: usize) -> rusqlite::Result<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(s)
        .map(|d| d.with_timezone(&Utc))
        .map_err(|e| {
            rusqlite::Error::FromSqlConversionFailure(col, rusqlite::types::Type::Text, Box::new(e))
        })
}

pub(crate) fn parse_opt_dt(
    s: Option<String>,
    col: usize,
) -> rusqlite::Result<Option<DateTime<Utc>>> {
    s.as_deref().map(|v| parse_dt(v, col)).transpose()
}

pub(crate) fn parse_date_col(s: &str, col: usize) -> rusqlite::Result<NaiveDate> {
    NaiveDate::parse_from_str(s, "%Y-%m-%d").map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(col, rusqlite::types::Type::Text, Box::new(e))
    })
}

fn parse_opt_date(s: Option<String>) -> Option<NaiveDate> {
    s.and_then(|v| NaiveDate::parse_from_str(&v, "%Y-%m-%d").ok())
}

fn row_to_checklist_item(row: &Row<'_>) -> rusqlite::Result<ChecklistItem> {
    Ok(ChecklistItem {
        id: row.get(0)?,
        task_id: row.get(1)?,
        title: row.get(2)?,
        completed: row.get::<_, i64>(3)? != 0,
        position: row.get(4)?,
    })
}

fn row_to_area(row: &Row<'_>) -> rusqlite::Result<Area> {
    Ok(Area {
        id: row.get(0)?,
        name: row.get(1)?,
        position: row.get(2)?,
        created_at: parse_dt(&row.get::<_, String>(3)?, 3)?,
        updated_at: parse_dt(&row.get::<_, String>(4)?, 4)?,
        deleted_at: parse_opt_dt(row.get(5)?, 5)?,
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
        schedule_state: ProjectScheduleState::from_db(&row.get::<_, String>(7)?),
        tags: Vec::new(),
        position: row.get(8)?,
        progress_done: 0,
        progress_total: 0,
        created_at: parse_dt(&row.get::<_, String>(9)?, 9)?,
        updated_at: parse_dt(&row.get::<_, String>(10)?, 10)?,
        completed_at: parse_opt_dt(row.get(11)?, 11)?,
        deleted_at: parse_opt_dt(row.get(12)?, 12)?,
    })
}

fn row_to_section(row: &Row<'_>) -> rusqlite::Result<Section> {
    Ok(Section {
        id: row.get(0)?,
        project_id: row.get(1)?,
        name: row.get(2)?,
        position: row.get(3)?,
        created_at: parse_dt(&row.get::<_, String>(4)?, 4)?,
        updated_at: parse_dt(&row.get::<_, String>(5)?, 5)?,
        deleted_at: parse_opt_dt(row.get(6)?, 6)?,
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
        created_at: parse_dt(&row.get::<_, String>(15)?, 15)?,
        updated_at: parse_dt(&row.get::<_, String>(16)?, 16)?,
        completed_at: parse_opt_dt(row.get(17)?, 17)?,
        deleted_at: parse_opt_dt(row.get(18)?, 18)?,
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

        // Even reopen -> complete again must leave a single open successor!
        store.reopen_task(&task.id).unwrap();
        let third = store.complete_task(&task.id, today).unwrap();
        assert!(third.next_occurrence.is_some());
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

    #[test]
    fn tx_guard_rolls_back_on_panic_and_subsequent_writes_commit() {
        let store = TaskStore::open_in_memory().unwrap();
        let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _ = store.with_immediate_tx::<(), _>(|| {
                store.create_area("Fantasma")?;
                panic!("falha simulada dentro da transação");
            });
        }));
        assert!(res.is_err());
        assert!(store.conn.is_autocommit());
        assert!(store.list_areas().unwrap().is_empty());

        // Next transaction commits normally instead of silently sitting inside a leaked tx.
        let ok = store.create_area("Real").unwrap();
        assert_eq!(store.list_areas().unwrap().len(), 1);
        assert_eq!(store.list_areas().unwrap()[0].id, ok.id);
    }

    #[test]
    fn purge_refuses_active_or_restored_entities() {
        let store = TaskStore::open_in_memory().unwrap();
        let t = store
            .create_task(CreateTaskInput {
                title: "Importante".into(),
                ..Default::default()
            })
            .unwrap();
        store.soft_delete_task(&t.id).unwrap();
        store.restore_task(&t.id).unwrap();

        let err = store.purge_task(&t.id);
        assert!(matches!(err, Err(DomainError::Conflict(_))));
        assert!(store.get_task(&t.id).is_ok());
    }

    #[test]
    fn trash_includes_and_restores_sections_checklist_and_checkins() {
        let store = TaskStore::open_in_memory().unwrap();
        let today = NaiveDate::from_ymd_opt(2026, 12, 1).unwrap();
        let proj = store
            .create_project(CreateProjectInput {
                name: "P".into(),
                ..Default::default()
            })
            .unwrap();
        let sec = store.create_section(&proj.id, "Fase 1").unwrap();
        let task = store
            .create_task(CreateTaskInput {
                title: "T".into(),
                project_id: Some(proj.id.clone()),
                section_id: Some(sec.id.clone()),
                checklist_titles: vec!["Passo A".into()],
                ..Default::default()
            })
            .unwrap();
        let cl_id = task.checklist[0].id.clone();

        let habit = store
            .create_habit(crate::model::CreateHabitInput {
                name: "H".into(),
                ..Default::default()
            })
            .unwrap();
        let ci = store
            .checkin_habit(
                crate::model::CheckinHabitInput {
                    habit_id: habit.id.clone(),
                    date: Some(today),
                    status: Some(CheckinStatus::Done),
                    value: None,
                    delta: None,
                    notes: None,
                },
                today,
            )
            .unwrap();

        store.soft_delete_section(&sec.id).unwrap();
        store.delete_checklist_item(&cl_id).unwrap();
        store.clear_habit_checkin(&habit.id, today).unwrap();

        let trash = store.list_trash().unwrap();
        assert_eq!(trash.sections.len(), 1);
        assert_eq!(trash.checklist_items.len(), 1);
        assert_eq!(trash.habit_checkins.len(), 1);
        assert_eq!(store.get_sidebar_counts(today).unwrap().trash, 3);

        // Restoring section preserves task's section_id link!
        store.restore_section(&sec.id).unwrap();
        assert_eq!(store.get_task(&task.id).unwrap().section_id.as_deref(), Some(sec.id.as_str()));

        store.restore_checklist_item(&cl_id).unwrap();
        assert_eq!(store.get_task(&task.id).unwrap().checklist.len(), 1);

        store.restore_habit_checkin(&ci.id).unwrap();
        assert_eq!(store.get_sidebar_counts(today).unwrap().trash, 0);
    }

    #[test]
    fn complete_project_with_children_keeps_recurring_series_alive_detached() {
        let store = TaskStore::open_in_memory().unwrap();
        let today = NaiveDate::from_ymd_opt(2026, 12, 1).unwrap();
        let area = store.create_area("Pesquisa").unwrap();
        let proj = store
            .create_project(CreateProjectInput {
                name: "Artigo".into(),
                area_id: Some(area.id.clone()),
                ..Default::default()
            })
            .unwrap();
        let rec = store
            .create_task(CreateTaskInput {
                title: "Backup semanal".into(),
                schedule_state: Some(ScheduleState::Scheduled),
                planned_date: Some(today),
                recurrence: Some(RecurrenceRule::Daily),
                project_id: Some(proj.id.clone()),
                ..Default::default()
            })
            .unwrap();

        store.complete_project_at(&proj.id, true, today).unwrap();
        assert_eq!(store.get_task(&rec.id).unwrap().status, TaskStatus::Completed);
        assert!(store.list_by_project(&proj.id, false).unwrap().is_empty());

        // Next occurrence spawned detached into the project's Area!
        let upcoming = store.list_upcoming(today).unwrap();
        assert_eq!(upcoming.len(), 1);
        assert_eq!(upcoming[0].title, "Backup semanal");
        assert_eq!(upcoming[0].project_id, None);
        assert_eq!(upcoming[0].area_id.as_deref(), Some(area.id.as_str()));
    }

    #[test]
    fn recompleting_recurring_task_restores_trashed_successor_instead_of_duplicating() {
        let store = TaskStore::open_in_memory().unwrap();
        let today = NaiveDate::from_ymd_opt(2026, 12, 1).unwrap();
        let t = store
            .create_task(CreateTaskInput {
                title: "Revisar".into(),
                schedule_state: Some(ScheduleState::Scheduled),
                planned_date: Some(today),
                recurrence: Some(RecurrenceRule::Daily),
                ..Default::default()
            })
            .unwrap();

        let r1 = store.complete_task(&t.id, today).unwrap();
        let succ = r1.next_occurrence.unwrap();
        store.soft_delete_task(&succ.id).unwrap();
        store.reopen_task(&t.id).unwrap();
        let r2 = store.complete_task(&t.id, today).unwrap();
        assert_eq!(r2.next_occurrence.unwrap().id, succ.id);
        assert_eq!(store.list_upcoming(today).unwrap().len(), 1);
        assert!(store.list_trash().unwrap().tasks.is_empty());
    }

    #[test]
    fn quick_add_rejects_missing_child_project_without_falling_back_to_parent() {
        let store = TaskStore::open_in_memory().unwrap();
        store
            .create_project(CreateProjectInput {
                name: "Mestrado".into(),
                ..Default::default()
            })
            .unwrap();

        let err = store.quick_add_resolved(
            "Estudar".into(),
            Priority::P4,
            None,
            None,
            None,
            None,
            None,
            Some(&["Mestrado".into(), "Física".into()]),
            None,
            false,
            None,
            None,
            None,
            vec![],
        );
        assert!(matches!(err, Err(DomainError::NotFound(_))));
    }

    #[test]
    fn anytime_excludes_scheduled_tasks_and_supports_someday_tagged_projects() {
        let store = TaskStore::open_in_memory().unwrap();
        let today = NaiveDate::from_ymd_opt(2026, 12, 1).unwrap();
        let proj = store
            .create_project(CreateProjectInput {
                name: "Ideias".into(),
                schedule_state: Some(ProjectScheduleState::Someday),
                tag_names: vec!["futuro".into()],
                ..Default::default()
            })
            .unwrap();
        assert_eq!(proj.schedule_state, ProjectScheduleState::Someday);
        assert_eq!(proj.tags.len(), 1);
        assert_eq!(proj.tags[0].name, "futuro");

        store
            .create_task(CreateTaskInput {
                title: "Agendada".into(),
                schedule_state: Some(ScheduleState::Scheduled),
                planned_date: Some(today),
                ..Default::default()
            })
            .unwrap();
        store
            .create_task(CreateTaskInput {
                title: "Livre".into(),
                schedule_state: Some(ScheduleState::Anytime),
                ..Default::default()
            })
            .unwrap();

        let anytime = store.list_anytime().unwrap();
        assert_eq!(anytime.len(), 1);
        assert_eq!(anytime[0].title, "Livre");
        assert_eq!(store.get_sidebar_counts(today).unwrap().anytime, 1);
        assert_eq!(store.list_open_tasks().unwrap().len(), 2);
    }

    fn daily_task(store: &TaskStore, day: NaiveDate) -> Task {
        store
            .create_task(CreateTaskInput {
                title: "Regar plantas".into(),
                planned_date: Some(day),
                recurrence: Some(RecurrenceRule::Daily),
                checklist_titles: vec!["Sala".into()],
                ..Default::default()
            })
            .unwrap()
    }

    #[test]
    fn reopening_recurring_task_withdraws_untouched_successor() {
        let store = TaskStore::open_in_memory().unwrap();
        let day = NaiveDate::from_ymd_opt(2026, 12, 1).unwrap();
        let task = daily_task(&store, day);

        store.complete_task(&task.id, day).unwrap();
        store.reopen_task(&task.id).unwrap();
        let open = store.list_open_tasks().unwrap();
        assert_eq!(open.len(), 1);
        assert_eq!(open[0].id, task.id);

        // Completing one day later schedules from the new completion date, not from the stale successor.
        let next = store
            .complete_task(&task.id, day + Duration::days(1))
            .unwrap()
            .next_occurrence
            .unwrap();
        assert_eq!(next.planned_date, Some(day + Duration::days(2)));
        assert_eq!(store.list_open_tasks().unwrap().len(), 1);
    }

    #[test]
    fn reopening_recurring_task_keeps_successor_with_user_work() {
        let store = TaskStore::open_in_memory().unwrap();
        let day = NaiveDate::from_ymd_opt(2026, 12, 1).unwrap();

        let edited = daily_task(&store, day);
        let next = store
            .complete_task(&edited.id, day)
            .unwrap()
            .next_occurrence
            .unwrap();
        store
            .update_task(
                &next.id,
                UpdateTaskInput {
                    notes: Some("adubar".into()),
                    ..Default::default()
                },
            )
            .unwrap();
        store.reopen_task(&edited.id).unwrap();
        assert!(store.get_task(&next.id).unwrap().deleted_at.is_none());

        let checked = daily_task(&store, day);
        let next = store
            .complete_task(&checked.id, day)
            .unwrap()
            .next_occurrence
            .unwrap();
        store.toggle_checklist_item(&next.checklist[0].id).unwrap();
        store.reopen_task(&checked.id).unwrap();
        assert!(store.get_task(&next.id).unwrap().deleted_at.is_none());
    }

    #[test]
    fn completed_projects_can_be_listed_and_reopened() {
        let store = TaskStore::open_in_memory().unwrap();
        let project = store
            .create_project(CreateProjectInput {
                name: "Artigo".into(),
                ..Default::default()
            })
            .unwrap();
        store.complete_project(&project.id, false).unwrap();
        assert!(store.list_projects(false).unwrap().is_empty());
        assert_eq!(store.list_completed_projects().unwrap()[0].id, project.id);

        store.reopen_project(&project.id).unwrap();
        assert!(store.list_completed_projects().unwrap().is_empty());
        assert_eq!(store.list_projects(false).unwrap().len(), 1);

        store.soft_delete_project(&project.id).unwrap();
        assert!(store.reopen_project(&project.id).is_err());
    }

    #[test]
    fn undo_project_completion_reopens_only_what_call_completed() {
        let store = TaskStore::open_in_memory().unwrap();
        let today = NaiveDate::from_ymd_opt(2026, 12, 1).unwrap();

        let parent = store
            .create_project(CreateProjectInput {
                name: "Mestrado".into(),
                ..Default::default()
            })
            .unwrap();
        let child_open = store
            .create_project(CreateProjectInput {
                name: "Cap 2".into(),
                parent_project_id: Some(parent.id.clone()),
                ..Default::default()
            })
            .unwrap();
        let child_prev_done = store
            .create_project(CreateProjectInput {
                name: "Cap 1".into(),
                parent_project_id: Some(parent.id.clone()),
                ..Default::default()
            })
            .unwrap();
        store.complete_project_at(&child_prev_done.id, false, today).unwrap();

        let t_parent_open = store
            .create_task(CreateTaskInput {
                title: "Revisar introdução".into(),
                project_id: Some(parent.id.clone()),
                ..Default::default()
            })
            .unwrap();
        let t_parent_prev_done = store
            .create_task(CreateTaskInput {
                title: "Definir tema".into(),
                project_id: Some(parent.id.clone()),
                ..Default::default()
            })
            .unwrap();
        store.complete_task(&t_parent_prev_done.id, today).unwrap();

        let t_child_open = store
            .create_task(CreateTaskInput {
                title: "Rodar malha".into(),
                project_id: Some(child_open.id.clone()),
                ..Default::default()
            })
            .unwrap();
        let t_child_prev_done = store
            .create_task(CreateTaskInput {
                title: "Baixar dados".into(),
                project_id: Some(child_open.id.clone()),
                ..Default::default()
            })
            .unwrap();
        store.complete_task(&t_child_prev_done.id, today).unwrap();

        let completion = store
            .complete_project_cascade_at(&parent.id, true, today)
            .unwrap();
        assert_eq!(completion.project.status, ProjectStatus::Completed);
        assert_eq!(completion.completed_project_ids, vec![child_open.id.clone()]);
        assert_eq!(completion.completed_task_ids.len(), 2);
        assert!(completion.completed_task_ids.contains(&t_parent_open.id));
        assert!(completion.completed_task_ids.contains(&t_child_open.id));

        let reopened = store
            .undo_project_completion(
                &completion.project.id,
                &completion.completed_project_ids,
                &completion.completed_task_ids,
            )
            .unwrap();
        assert_eq!(reopened.status, ProjectStatus::Active);
        assert_eq!(
            store.get_project(&child_open.id).unwrap().status,
            ProjectStatus::Active
        );
        assert_eq!(
            store.get_project(&child_prev_done.id).unwrap().status,
            ProjectStatus::Completed
        );
        assert_eq!(store.get_task(&t_parent_open.id).unwrap().status, TaskStatus::Open);
        assert_eq!(store.get_task(&t_child_open.id).unwrap().status, TaskStatus::Open);
        assert_eq!(
            store.get_task(&t_parent_prev_done.id).unwrap().status,
            TaskStatus::Completed
        );
        assert_eq!(
            store.get_task(&t_child_prev_done.id).unwrap().status,
            TaskStatus::Completed
        );

        // Completing only the project reports no cascaded ids and undo reopens just the project.
        let solo = store
            .complete_project_cascade_at(&parent.id, false, today)
            .unwrap();
        assert!(solo.completed_project_ids.is_empty());
        assert!(solo.completed_task_ids.is_empty());
        store
            .undo_project_completion(
                &solo.project.id,
                &solo.completed_project_ids,
                &solo.completed_task_ids,
            )
            .unwrap();
        assert_eq!(
            store.get_project(&parent.id).unwrap().status,
            ProjectStatus::Active
        );

        // Trashed child/task are skipped, and a trashed root project fails with NotFound.
        let again = store
            .complete_project_cascade_at(&parent.id, true, today)
            .unwrap();
        store.soft_delete_project(&child_open.id).unwrap();
        store.soft_delete_task(&t_parent_open.id).unwrap();
        store
            .undo_project_completion(
                &again.project.id,
                &again.completed_project_ids,
                &again.completed_task_ids,
            )
            .unwrap();
        assert_eq!(
            store.get_project(&parent.id).unwrap().status,
            ProjectStatus::Active
        );
        assert!(store.get_project(&child_open.id).unwrap().deleted_at.is_some());
        assert_eq!(
            store.get_project(&child_open.id).unwrap().status,
            ProjectStatus::Completed
        );
        assert!(store.get_task(&t_parent_open.id).unwrap().deleted_at.is_some());
        assert_eq!(
            store.get_task(&t_parent_open.id).unwrap().status,
            TaskStatus::Completed
        );

        store.soft_delete_project(&parent.id).unwrap();
        assert!(matches!(
            store.undo_project_completion(&parent.id, &[], &[]),
            Err(DomainError::NotFound(_))
        ));
    }

    #[test]
    fn undo_project_completion_handles_recurrence_and_ignores_foreign_ids() {
        let store = TaskStore::open_in_memory().unwrap();
        let today = NaiveDate::from_ymd_opt(2026, 12, 1).unwrap();
        let area = store.create_area("Pesquisa").unwrap();

        // Untouched recurring occurrence is withdrawn so only one open occurrence remains.
        let proj = store
            .create_project(CreateProjectInput {
                name: "Artigo".into(),
                area_id: Some(area.id.clone()),
                ..Default::default()
            })
            .unwrap();
        let rec = store
            .create_task(CreateTaskInput {
                title: "Backup".into(),
                schedule_state: Some(ScheduleState::Scheduled),
                planned_date: Some(today),
                recurrence: Some(RecurrenceRule::Daily),
                project_id: Some(proj.id.clone()),
                ..Default::default()
            })
            .unwrap();

        // Foreign project, child, and task that must never be touched when undoing `proj`.
        let other = store
            .create_project(CreateProjectInput {
                name: "Outro".into(),
                ..Default::default()
            })
            .unwrap();
        let other_child = store
            .create_project(CreateProjectInput {
                name: "Outro filho".into(),
                parent_project_id: Some(other.id.clone()),
                ..Default::default()
            })
            .unwrap();
        let other_task = store
            .create_task(CreateTaskInput {
                title: "Tarefa alheia".into(),
                project_id: Some(other_child.id.clone()),
                ..Default::default()
            })
            .unwrap();
        store.complete_project_at(&other.id, true, today).unwrap();

        let completion = store.complete_project_cascade_at(&proj.id, true, today).unwrap();
        assert_eq!(completion.completed_task_ids, vec![rec.id.clone()]);
        assert_eq!(store.list_open_tasks().unwrap().len(), 1);

        let mut forged_projects = completion.completed_project_ids.clone();
        forged_projects.push(other.id.clone());
        forged_projects.push(other_child.id.clone());
        let mut forged_tasks = completion.completed_task_ids.clone();
        forged_tasks.push(other_task.id.clone());

        store
            .undo_project_completion(&proj.id, &forged_projects, &forged_tasks)
            .unwrap();

        let open = store.list_open_tasks().unwrap();
        assert_eq!(open.len(), 1);
        assert_eq!(open[0].id, rec.id);
        assert_eq!(
            store.get_project(&other.id).unwrap().status,
            ProjectStatus::Completed
        );
        assert_eq!(
            store.get_project(&other_child.id).unwrap().status,
            ProjectStatus::Completed
        );
        assert_eq!(
            store.get_task(&other_task.id).unwrap().status,
            TaskStatus::Completed
        );

        // Edited recurring occurrence is preserved when undoing project completion.
        let proj2 = store
            .create_project(CreateProjectInput {
                name: "Artigo 2".into(),
                area_id: Some(area.id),
                ..Default::default()
            })
            .unwrap();
        let rec2 = store
            .create_task(CreateTaskInput {
                title: "Sincronizar".into(),
                schedule_state: Some(ScheduleState::Scheduled),
                planned_date: Some(today),
                recurrence: Some(RecurrenceRule::Daily),
                project_id: Some(proj2.id.clone()),
                ..Default::default()
            })
            .unwrap();

        let c2 = store.complete_project_cascade_at(&proj2.id, true, today).unwrap();
        let spawned = store
            .list_open_tasks()
            .unwrap()
            .into_iter()
            .find(|t| t.title == "Sincronizar" && t.id != rec2.id)
            .unwrap();
        store
            .update_task(
                &spawned.id,
                UpdateTaskInput {
                    notes: Some("ajustado manualmente".into()),
                    ..Default::default()
                },
            )
            .unwrap();

        store
            .undo_project_completion(&proj2.id, &c2.completed_project_ids, &c2.completed_task_ids)
            .unwrap();
        assert_eq!(store.get_task(&rec2.id).unwrap().status, TaskStatus::Open);
        assert!(store.get_task(&spawned.id).unwrap().deleted_at.is_none());
        assert_eq!(store.get_task(&spawned.id).unwrap().status, TaskStatus::Open);
    }

    #[test]
    fn update_project_moves_subproject_into_area_and_validates_area() {
        let store = TaskStore::open_in_memory().unwrap();
        let area = store.create_area("Trabalho").unwrap();
        let parent = store
            .create_project(CreateProjectInput {
                name: "Pai".into(),
                ..Default::default()
            })
            .unwrap();
        let child = store
            .create_project(CreateProjectInput {
                name: "Filho".into(),
                parent_project_id: Some(parent.id.clone()),
                ..Default::default()
            })
            .unwrap();

        // Missing area_id must be rejected instead of silently ignored.
        let missing = store.update_project(
            &child.id,
            UpdateProjectInput {
                area_id: Some(Some("area-inexistente".into())),
                ..Default::default()
            },
        );
        assert!(matches!(missing, Err(DomainError::NotFound(_))));

        // Setting area_id without explicitly passing parent_project_id: Some(None) reparents cleanly.
        let moved = store
            .update_project(
                &child.id,
                UpdateProjectInput {
                    area_id: Some(Some(area.id.clone())),
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(moved.area_id.as_deref(), Some(area.id.as_str()));
        assert_eq!(moved.parent_project_id, None);
    }

    #[test]
    fn update_task_unscheduling_and_detaching_routes_to_inbox() {
        let store = TaskStore::open_in_memory().unwrap();
        let today = NaiveDate::from_ymd_opt(2026, 12, 1).unwrap();
        let proj = store
            .create_project(CreateProjectInput {
                name: "Projeto".into(),
                ..Default::default()
            })
            .unwrap();
        let task = store
            .create_task(CreateTaskInput {
                title: "Planejada no projeto".into(),
                schedule_state: Some(ScheduleState::Scheduled),
                planned_date: Some(today),
                project_id: Some(proj.id),
                ..Default::default()
            })
            .unwrap();

        let updated = store
            .update_task(
                &task.id,
                UpdateTaskInput {
                    planned_date: Some(None),
                    project_id: Some(None),
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(updated.project_id, None);
        assert_eq!(updated.area_id, None);
        assert_eq!(updated.planned_date, None);
        assert_eq!(updated.schedule_state, ScheduleState::Inbox);
    }

    #[test]
    fn list_by_tag_deduplicates_and_sorts_unicode_case_equivalent_tags() {
        let store = TaskStore::open_in_memory().unwrap();
        let t_low = store
            .create_task(CreateTaskInput {
                title: "Baixa".into(),
                priority: Priority::P4,
                ..Default::default()
            })
            .unwrap();
        let t_high = store
            .create_task(CreateTaskInput {
                title: "Alta".into(),
                priority: Priority::P1,
                ..Default::default()
            })
            .unwrap();

        store
            .conn
            .execute(
                "INSERT INTO tags (id, name) VALUES ('tag-upper', 'Ética'), ('tag-lower', 'ética')",
                [],
            )
            .unwrap();
        store
            .conn
            .execute(
                "INSERT INTO task_tags (task_id, tag_id) VALUES (?1, 'tag-upper'), (?1, 'tag-lower'), (?2, 'tag-lower')",
                params![t_low.id, t_high.id],
            )
            .unwrap();

        let listed = store.list_by_tag("ética").unwrap();
        let ids: Vec<&str> = listed.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(ids, vec![t_high.id.as_str(), t_low.id.as_str()]);
    }
}
