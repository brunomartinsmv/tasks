use chrono::{Datelike, NaiveDate, Utc};
use rusqlite::{OptionalExtension, Row, params};
use uuid::Uuid;

use crate::error::{DomainError, DomainResult};
use crate::model::{
    Countdown, CountdownDirection, CountdownView, CreateCountdownInput, ProjectStatus, TaskStatus,
    UpdateCountdownInput,
};
use crate::store::{TaskStore, parse_date_col, parse_dt, parse_opt_dt};

impl TaskStore {
    pub fn create_countdown(
        &self,
        input: CreateCountdownInput,
        today: NaiveDate,
    ) -> DomainResult<CountdownView> {
        if input.project_id.is_some() && input.task_id.is_some() {
            return Err(DomainError::InvalidInput(
                "Countdown pode espelhar um Projeto ou uma Tarefa, não ambos".into(),
            ));
        }

        let id = Uuid::new_v4().to_string();
        let now = Utc::now();

        self.with_immediate_tx(|| {
            let (derived_title, derived_date) =
                self.resolve_countdown_link(&input.project_id, &input.task_id)?;

            let title = if input.title.trim().is_empty() {
                derived_title.ok_or_else(|| {
                    DomainError::InvalidInput("Título do Countdown não pode ser vazio".into())
                })?
            } else {
                input.title.trim().to_string()
            };

            let target_date = input.target_date.or(derived_date).ok_or_else(|| {
                DomainError::InvalidInput(
                    "Informe uma data-alvo ou vincule a um Projeto/Tarefa com Prazo definido"
                        .into(),
                )
            })?;

            let repeat_yearly = input.repeat_yearly
                && input.direction == CountdownDirection::Down
                && input.project_id.is_none()
                && input.task_id.is_none();
            let position = self.next_position("countdowns")?;
            self.conn.execute(
                "INSERT INTO countdowns (id, title, notes, target_date, direction, repeat_yearly, pinned, project_id, task_id, position, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
                params![
                    id,
                    title,
                    input.notes,
                    target_date.format("%Y-%m-%d").to_string(),
                    input.direction.as_str(),
                    if repeat_yearly { 1 } else { 0 },
                    if input.pinned { 1 } else { 0 },
                    input.project_id,
                    input.task_id,
                    position,
                    now.to_rfc3339(),
                    now.to_rfc3339(),
                ],
            )?;
            self.bump_revision()?;
            Ok(())
        })?;

        let cd = self.get_countdown(&id)?;
        Ok(self.hydrate_countdown(cd, today))
    }

    pub fn update_countdown(
        &self,
        id: &str,
        input: UpdateCountdownInput,
        today: NaiveDate,
    ) -> DomainResult<CountdownView> {
        self.with_immediate_tx(|| {
            let existing = self.get_countdown(id)?;
            let title = match input.title {
                Some(t) => {
                    let clean = t.trim().to_string();
                    if clean.is_empty() {
                        return Err(DomainError::InvalidInput(
                            "Título do Countdown não pode ser vazio".into(),
                        ));
                    }
                    clean
                }
                None => existing.title,
            };
            let notes = input.notes.unwrap_or(existing.notes);
            let direction = input.direction.unwrap_or(existing.direction);
            let repeat_yearly = input.repeat_yearly.unwrap_or(existing.repeat_yearly);
            let pinned = input.pinned.unwrap_or(existing.pinned);

            let proj_changed = input.project_id.is_some();
            let task_changed = input.task_id.is_some();
            let mut project_id = match input.project_id {
                Some(p) => p,
                None => existing.project_id,
            };
            let mut task_id = match input.task_id {
                Some(t) => t,
                None => existing.task_id,
            };
            if proj_changed && project_id.is_some() {
                task_id = None;
            } else if task_changed && task_id.is_some() {
                project_id = None;
            }

            let (_, derived_date) = if proj_changed || task_changed {
                self.resolve_countdown_link(&project_id, &task_id)?
            } else {
                (None, None)
            };
            let target_date = input
                .target_date
                .or(derived_date)
                .unwrap_or(existing.target_date);
            let repeat_yearly = repeat_yearly
                && direction == CountdownDirection::Down
                && project_id.is_none()
                && task_id.is_none();

            let now = Utc::now().to_rfc3339();
            self.conn.execute(
                "UPDATE countdowns
                 SET title = ?1, notes = ?2, target_date = ?3, direction = ?4, repeat_yearly = ?5,
                     pinned = ?6, project_id = ?7, task_id = ?8, updated_at = ?9
                 WHERE id = ?10",
                params![
                    title,
                    notes,
                    target_date.format("%Y-%m-%d").to_string(),
                    direction.as_str(),
                    if repeat_yearly { 1 } else { 0 },
                    if pinned { 1 } else { 0 },
                    project_id,
                    task_id,
                    now,
                    id,
                ],
            )?;
            self.bump_revision()?;
            Ok(())
        })?;

        let cd = self.get_countdown(id)?;
        Ok(self.hydrate_countdown(cd, today))
    }

    pub fn soft_delete_countdown(&self, id: &str) -> DomainResult<()> {
        self.with_immediate_tx(|| {
            let now = Utc::now().to_rfc3339();
            let changed = self.conn.execute(
                "UPDATE countdowns SET deleted_at = ?1, deleted_batch_id = NULL, updated_at = ?1 WHERE id = ?2 AND deleted_at IS NULL",
                params![now, id],
            )?;
            if changed == 0 {
                return Err(DomainError::NotFound(format!("Countdown {id}")));
            }
            self.bump_revision()?;
            Ok(())
        })
    }

    pub fn restore_countdown(&self, id: &str, today: NaiveDate) -> DomainResult<CountdownView> {
        self.with_immediate_tx(|| {
            let now = Utc::now().to_rfc3339();
            let changed = self.conn.execute(
                "UPDATE countdowns SET deleted_at = NULL, deleted_batch_id = NULL, updated_at = ?1 WHERE id = ?2",
                params![now, id],
            )?;
            if changed == 0 {
                return Err(DomainError::NotFound(format!("Countdown {id}")));
            }
            self.bump_revision()?;
            Ok(())
        })?;
        let cd = self.get_countdown(id)?;
        Ok(self.hydrate_countdown(cd, today))
    }

    pub fn purge_countdown(&self, id: &str) -> DomainResult<()> {
        self.with_immediate_tx(|| {
            let changed = self.conn.execute(
                "DELETE FROM countdowns WHERE id = ?1 AND deleted_at IS NOT NULL",
                params![id],
            )?;
            if changed == 0 {
                return Err(DomainError::Conflict(format!(
                    "Countdown {id} não está na Lixeira (pode ter sido restaurado)"
                )));
            }
            self.bump_revision()?;
            Ok(())
        })
    }

    pub fn get_countdown(&self, id: &str) -> DomainResult<Countdown> {
        self.conn
            .query_row(
                "SELECT id, title, notes, target_date, direction, repeat_yearly, pinned, project_id, task_id, position, created_at, updated_at, deleted_at
                 FROM countdowns WHERE id = ?1",
                params![id],
                row_to_countdown,
            )
            .optional()?
            .ok_or_else(|| DomainError::NotFound(format!("Countdown {id}")))
    }

    pub fn list_countdowns(&self, today: NaiveDate) -> DomainResult<Vec<CountdownView>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, title, notes, target_date, direction, repeat_yearly, pinned, project_id, task_id, position, created_at, updated_at, deleted_at
             FROM countdowns WHERE deleted_at IS NULL ORDER BY pinned DESC, position ASC, target_date ASC",
        )?;
        let raw = stmt
            .query_map([], row_to_countdown)?
            .collect::<Result<Vec<_>, _>>()?;
        let mut views: Vec<CountdownView> = raw
            .into_iter()
            .map(|c| self.hydrate_countdown(c, today))
            .collect();
        // Sort pinned first, then countdowns (Down) by soonest date, then countups (Up) by most recent
        views.sort_by(|a, b| {
            let dir_rank = |d: CountdownDirection| match d {
                CountdownDirection::Down => 0u8,
                CountdownDirection::Up => 1u8,
            };
            b.countdown
                .pinned
                .cmp(&a.countdown.pinned)
                .then_with(|| dir_rank(a.countdown.direction).cmp(&dir_rank(b.countdown.direction)))
                .then_with(|| a.days_delta.cmp(&b.days_delta))
        });
        Ok(views)
    }

    pub fn list_pinned_countdowns(&self, today: NaiveDate) -> DomainResult<Vec<CountdownView>> {
        Ok(self
            .list_countdowns(today)?
            .into_iter()
            .filter(|c| c.countdown.pinned)
            .collect())
    }

    pub fn list_deleted_countdowns(&self) -> DomainResult<Vec<Countdown>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, title, notes, target_date, direction, repeat_yearly, pinned, project_id, task_id, position, created_at, updated_at, deleted_at
             FROM countdowns WHERE deleted_at IS NOT NULL ORDER BY deleted_at DESC",
        )?;
        let rows = stmt
            .query_map([], row_to_countdown)?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    fn resolve_countdown_link(
        &self,
        project_id: &Option<String>,
        task_id: &Option<String>,
    ) -> DomainResult<(Option<String>, Option<NaiveDate>)> {
        if let Some(pid) = project_id {
            let proj = self.get_project(pid)?;
            if proj.deleted_at.is_some() {
                return Err(DomainError::NotFound(format!("Projeto {pid}")));
            }
            return Ok((Some(proj.name), proj.deadline));
        }
        if let Some(tid) = task_id {
            let task = self.get_task(tid)?;
            if task.deleted_at.is_some() {
                return Err(DomainError::NotFound(format!("Tarefa {tid}")));
            }
            return Ok((Some(task.title), task.deadline));
        }
        Ok((None, None))
    }

    fn hydrate_countdown(&self, countdown: Countdown, today: NaiveDate) -> CountdownView {
        let mut linked_kind = None;
        let mut linked_name = None;
        let mut base_date = countdown.target_date;

        if let Some(ref pid) = countdown.project_id
            && let Ok(proj) = self.get_project(pid)
            && proj.deleted_at.is_none()
            && proj.status == ProjectStatus::Active
        {
            linked_kind = Some("project".into());
            linked_name = Some(proj.name);
            if let Some(dl) = proj.deadline {
                base_date = dl;
            }
        } else if let Some(ref tid) = countdown.task_id
            && let Ok(task) = self.get_task(tid)
            && task.deleted_at.is_none()
            && task.status == TaskStatus::Open
        {
            linked_kind = Some("task".into());
            linked_name = Some(task.title);
            if let Some(dl) = task.deadline {
                base_date = dl;
            }
        }

        let effective_date = if countdown.repeat_yearly
            && countdown.direction == CountdownDirection::Down
            && linked_kind.is_none()
        {
            next_yearly_date(base_date, today)
        } else {
            base_date
        };

        let days_delta = match countdown.direction {
            CountdownDirection::Down => (effective_date - today).num_days(),
            CountdownDirection::Up => (today - effective_date).num_days(),
        };

        CountdownView {
            countdown,
            effective_date,
            days_delta,
            linked_kind,
            linked_name,
        }
    }
}

fn next_yearly_date(base: NaiveDate, today: NaiveDate) -> NaiveDate {
    if base >= today {
        return base;
    }
    let m = base.month();
    let d = base.day();
    let make = |y: i32| -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, d)
            .or_else(|| NaiveDate::from_ymd_opt(y, m, 28))
            .unwrap_or(today)
    };
    let this_year = make(today.year());
    if this_year >= today {
        this_year
    } else {
        make(today.year() + 1)
    }
}

fn row_to_countdown(row: &Row<'_>) -> rusqlite::Result<Countdown> {
    let date_str: String = row.get(3)?;
    let target_date = parse_date_col(&date_str, 3)?;
    let deleted_at: Option<String> = row.get(12)?;

    Ok(Countdown {
        id: row.get(0)?,
        title: row.get(1)?,
        notes: row.get(2)?,
        target_date,
        direction: CountdownDirection::from_db(&row.get::<_, String>(4)?),
        repeat_yearly: row.get::<_, i64>(5)? != 0,
        pinned: row.get::<_, i64>(6)? != 0,
        project_id: row.get(7)?,
        task_id: row.get(8)?,
        position: row.get(9)?,
        created_at: parse_dt(&row.get::<_, String>(10)?, 10)?,
        updated_at: parse_dt(&row.get::<_, String>(11)?, 11)?,
        deleted_at: parse_opt_dt(deleted_at, 12)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{CreateProjectInput, UpdateProjectInput};

    #[test]
    fn countdown_mirrors_linked_project_deadline_changes() {
        let store = TaskStore::open_in_memory().unwrap();
        let today = NaiveDate::from_ymd_opt(2026, 11, 30).unwrap();
        let proj = store
            .create_project(CreateProjectInput {
                name: "Qualificação".into(),
                deadline: Some(NaiveDate::from_ymd_opt(2026, 12, 20).unwrap()),
                ..Default::default()
            })
            .unwrap();

        let cd = store
            .create_countdown(
                CreateCountdownInput {
                    title: String::new(),
                    notes: String::new(),
                    target_date: None,
                    direction: CountdownDirection::Down,
                    repeat_yearly: false,
                    pinned: true,
                    project_id: Some(proj.id.clone()),
                    task_id: None,
                },
                today,
            )
            .unwrap();
        assert_eq!(cd.countdown.title, "Qualificação");

        store
            .update_project(
                &proj.id,
                UpdateProjectInput {
                    deadline: Some(Some(NaiveDate::from_ymd_opt(2026, 12, 30).unwrap())),
                    ..Default::default()
                },
            )
            .unwrap();

        let list = store.list_countdowns(today).unwrap();
        assert_eq!(
            list[0].effective_date,
            NaiveDate::from_ymd_opt(2026, 12, 30).unwrap()
        );
        assert_eq!(list[0].days_delta, 30);
    }

    #[test]
    fn yearly_countdown_rolls_forward_after_passing() {
        let store = TaskStore::open_in_memory().unwrap();
        let today = NaiveDate::from_ymd_opt(2026, 11, 30).unwrap();

        store
            .create_countdown(
                CreateCountdownInput {
                    title: "Aniversário".into(),
                    notes: String::new(),
                    target_date: Some(NaiveDate::from_ymd_opt(2026, 3, 15).unwrap()),
                    direction: CountdownDirection::Down,
                    repeat_yearly: true,
                    pinned: false,
                    project_id: None,
                    task_id: None,
                },
                today,
            )
            .unwrap();

        let list = store.list_countdowns(today).unwrap();
        assert_eq!(
            list[0].effective_date,
            NaiveDate::from_ymd_opt(2027, 3, 15).unwrap()
        );
        assert!(list[0].days_delta > 0);
    }

    #[test]
    fn yearly_countdown_preserves_future_start_year() {
        let store = TaskStore::open_in_memory().unwrap();
        let today = NaiveDate::from_ymd_opt(2026, 12, 1).unwrap();
        let future_target = NaiveDate::from_ymd_opt(2030, 12, 31).unwrap();

        let created = store
            .create_countdown(
                CreateCountdownInput {
                    title: "Marco 2030".into(),
                    notes: String::new(),
                    target_date: Some(future_target),
                    direction: CountdownDirection::Down,
                    repeat_yearly: true,
                    pinned: false,
                    project_id: None,
                    task_id: None,
                },
                today,
            )
            .unwrap();
        assert_eq!(created.effective_date, future_target);
        assert_eq!(created.days_delta, (future_target - today).num_days());
    }

    #[test]
    fn linked_and_count_up_countdowns_clear_repeat_yearly_and_reject_corrupt_date() {
        let store = TaskStore::open_in_memory().unwrap();
        let today = NaiveDate::from_ymd_opt(2026, 11, 30).unwrap();
        let past_deadline = NaiveDate::from_ymd_opt(2026, 3, 15).unwrap();
        let proj = store
            .create_project(CreateProjectInput {
                name: "Artigo".into(),
                deadline: Some(past_deadline),
                ..Default::default()
            })
            .unwrap();

        let linked = store
            .create_countdown(
                CreateCountdownInput {
                    title: "Prazo passado".into(),
                    notes: String::new(),
                    target_date: None,
                    direction: CountdownDirection::Down,
                    repeat_yearly: true,
                    pinned: false,
                    project_id: Some(proj.id.clone()),
                    task_id: None,
                },
                today,
            )
            .unwrap();
        assert!(!linked.countdown.repeat_yearly);
        assert_eq!(linked.effective_date, past_deadline);
        assert!(linked.days_delta < 0);

        let up = store
            .create_countdown(
                CreateCountdownInput {
                    title: "Sem açúcar".into(),
                    notes: String::new(),
                    target_date: Some(past_deadline),
                    direction: CountdownDirection::Up,
                    repeat_yearly: true,
                    pinned: false,
                    project_id: None,
                    task_id: None,
                },
                today,
            )
            .unwrap();
        assert!(!up.countdown.repeat_yearly);

        store
            .conn
            .execute(
                "UPDATE countdowns SET target_date = 'invalid-date' WHERE id = ?1",
                [&up.countdown.id],
            )
            .unwrap();
        assert!(matches!(
            store.list_countdowns(today),
            Err(DomainError::Database(_))
        ));
    }
}
