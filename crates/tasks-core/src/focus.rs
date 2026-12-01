use std::collections::HashMap;

use chrono::{DateTime, Duration, Local, NaiveDate, Utc};
use rusqlite::{OptionalExtension, Row, params};
use uuid::Uuid;

use crate::error::{DomainError, DomainResult};
use crate::model::{
    CheckinHabitInput, FinishFocusInput, FinishFocusResult, FocusBreakdownItem, FocusMode,
    FocusOverview, FocusSession, FocusSessionView, FocusSettings, FocusStatus, LogFocusInput,
    StartFocusInput,
};
use crate::store::TaskStore;

impl TaskStore {
    pub fn get_focus_settings(&self) -> DomainResult<FocusSettings> {
        let get_u16 = |key: &str, default: u16| -> u16 {
            self.conn
                .query_row("SELECT value FROM meta WHERE key = ?1", params![key], |r| {
                    r.get::<_, String>(0)
                })
                .optional()
                .ok()
                .flatten()
                .and_then(|v| v.parse::<u16>().ok())
                .unwrap_or(default)
        };

        Ok(FocusSettings {
            work_minutes: get_u16("focus_work_minutes", 25).clamp(1, 180),
            short_break_minutes: get_u16("focus_short_break_minutes", 5).clamp(1, 60),
            long_break_minutes: get_u16("focus_long_break_minutes", 15).clamp(1, 90),
            cycles_before_long_break: (get_u16("focus_cycles_before_long_break", 4).clamp(1, 12))
                as u8,
        })
    }

    pub fn update_focus_settings(&self, settings: FocusSettings) -> DomainResult<FocusSettings> {
        let clean = FocusSettings {
            work_minutes: settings.work_minutes.clamp(1, 180),
            short_break_minutes: settings.short_break_minutes.clamp(1, 60),
            long_break_minutes: settings.long_break_minutes.clamp(1, 90),
            cycles_before_long_break: settings.cycles_before_long_break.clamp(1, 12),
        };
        self.with_immediate_tx(|| {
            let pairs = [
                ("focus_work_minutes", clean.work_minutes.to_string()),
                (
                    "focus_short_break_minutes",
                    clean.short_break_minutes.to_string(),
                ),
                (
                    "focus_long_break_minutes",
                    clean.long_break_minutes.to_string(),
                ),
                (
                    "focus_cycles_before_long_break",
                    clean.cycles_before_long_break.to_string(),
                ),
            ];
            for (k, v) in pairs {
                self.conn.execute(
                    "INSERT INTO meta (key, value) VALUES (?1, ?2)
                     ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                    params![k, v],
                )?;
            }
            self.bump_revision()?;
            Ok(())
        })?;
        Ok(clean)
    }

    pub fn start_focus_session(
        &self,
        input: StartFocusInput,
        today: NaiveDate,
    ) -> DomainResult<FocusSessionView> {
        if input.task_id.is_some() && input.habit_id.is_some() {
            return Err(DomainError::InvalidInput(
                "Uma Sessão de foco pode ser vinculada a uma Tarefa ou a um Hábito, não ambos"
                    .into(),
            ));
        }

        let id = Uuid::new_v4().to_string();
        let now = Utc::now();

        self.with_immediate_tx(|| {
            if let Some(ref tid) = input.task_id {
                let task = self.get_task(tid)?;
                if task.deleted_at.is_some() {
                    return Err(DomainError::NotFound(format!("Tarefa {tid}")));
                }
            }
            if let Some(ref hid) = input.habit_id {
                let habit = self.get_habit(hid)?;
                if habit.deleted_at.is_some() {
                    return Err(DomainError::NotFound(format!("Hábito {hid}")));
                }
            }

            // Record real elapsed seconds on any previously running session before interrupting it.
            let mut stmt = self.conn.prepare(
                "SELECT id, mode, status, planned_seconds, elapsed_seconds, started_at, ended_at, paused_at, paused_seconds, task_id, habit_id, notes
                 FROM focus_sessions WHERE status = 'running'",
            )?;
            let running = stmt
                .query_map([], row_to_focus_session)?
                .collect::<Result<Vec<_>, _>>()?;
            for prev in running {
                let mut real_elapsed = compute_effective_elapsed(&prev, now).min(24 * 3600);
                if prev.mode == FocusMode::Pomodoro
                    && let Some(planned) = prev.planned_seconds
                {
                    real_elapsed = real_elapsed.min(planned);
                }
                self.conn.execute(
                    "UPDATE focus_sessions
                     SET status = 'interrupted', elapsed_seconds = ?1, ended_at = ?2, paused_at = NULL
                     WHERE id = ?3 AND status = 'running'",
                    params![real_elapsed as i64, now.to_rfc3339(), prev.id],
                )?;
            }

            let settings = self.get_focus_settings()?;
            let planned_seconds = match input.mode {
                FocusMode::Pomodoro => {
                    let mins = input
                        .planned_minutes
                        .unwrap_or(settings.work_minutes)
                        .clamp(1, 180);
                    Some((mins as u32) * 60)
                }
                FocusMode::Stopwatch => None,
            };

            self.conn.execute(
                "INSERT INTO focus_sessions (id, mode, status, planned_seconds, elapsed_seconds, started_at, ended_at, paused_at, paused_seconds, local_date, task_id, habit_id, notes)
                 VALUES (?1, ?2, 'running', ?3, 0, ?4, NULL, NULL, 0, ?5, ?6, ?7, ?8)",
                params![
                    id,
                    input.mode.as_str(),
                    planned_seconds.map(|s| s as i64),
                    now.to_rfc3339(),
                    today.format("%Y-%m-%d").to_string(),
                    input.task_id,
                    input.habit_id,
                    input.notes,
                ],
            )?;
            self.bump_revision()?;
            Ok(())
        })?;

        let session = self.get_focus_session(&id)?;
        self.hydrate_focus_session(session)
    }

    pub fn pause_focus_session(&self, id: &str) -> DomainResult<FocusSessionView> {
        self.with_immediate_tx(|| {
            let existing = self.get_focus_session(id)?;
            if existing.status != FocusStatus::Running {
                return Err(DomainError::InvalidInput(
                    "Apenas sessões em andamento podem ser pausadas".into(),
                ));
            }
            if existing.paused_at.is_none() {
                let now = Utc::now();
                self.conn.execute(
                    "UPDATE focus_sessions SET paused_at = ?1 WHERE id = ?2 AND status = 'running' AND paused_at IS NULL",
                    params![now.to_rfc3339(), id],
                )?;
                self.bump_revision()?;
            }
            Ok(())
        })?;
        let session = self.get_focus_session(id)?;
        self.hydrate_focus_session(session)
    }

    pub fn resume_focus_session(&self, id: &str) -> DomainResult<FocusSessionView> {
        self.with_immediate_tx(|| {
            let existing = self.get_focus_session(id)?;
            if existing.status != FocusStatus::Running {
                return Err(DomainError::InvalidInput(
                    "Apenas sessões em andamento podem ser retomadas".into(),
                ));
            }
            if let Some(paused_at) = existing.paused_at {
                let now = Utc::now();
                let delta = (now - paused_at).num_seconds().max(0) as u32;
                let total_paused = existing.paused_seconds.saturating_add(delta);
                self.conn.execute(
                    "UPDATE focus_sessions SET paused_at = NULL, paused_seconds = ?1 WHERE id = ?2 AND status = 'running'",
                    params![total_paused as i64, id],
                )?;
                self.bump_revision()?;
            }
            Ok(())
        })?;
        let session = self.get_focus_session(id)?;
        self.hydrate_focus_session(session)
    }

    /// Idempotent completion/interruption: only mutates and credits linked Habits if the session was still `running`.
    pub fn finish_focus_session(
        &self,
        input: FinishFocusInput,
        today: NaiveDate,
    ) -> DomainResult<FinishFocusResult> {
        let mut habit_checkin_updated = None;

        self.with_immediate_tx(|| {
            let existing = self.get_focus_session(&input.id)?;
            if existing.status != FocusStatus::Running {
                return Ok(());
            }

            let status = if input.completed {
                FocusStatus::Completed
            } else {
                FocusStatus::Interrupted
            };
            let now = Utc::now();
            let notes = input.notes.unwrap_or(existing.notes.clone());

            // Clamp reported elapsed time against wall-clock elapsed AND planned duration for Pomodoro.
            let wall_elapsed = compute_effective_elapsed(&existing, now);
            let max_allowed = wall_elapsed.saturating_add(15);
            let mut final_elapsed = if input.elapsed_seconds == 0 && wall_elapsed > 0 {
                wall_elapsed
            } else {
                input.elapsed_seconds.min(max_allowed)
            };
            final_elapsed = final_elapsed.min(24 * 3600);
            if existing.mode == FocusMode::Pomodoro
                && let Some(planned) = existing.planned_seconds
            {
                final_elapsed = final_elapsed.min(planned);
            }

            let changed = self.conn.execute(
                "UPDATE focus_sessions
                 SET status = ?1, elapsed_seconds = ?2, ended_at = ?3, paused_at = NULL, notes = ?4
                 WHERE id = ?5 AND status = 'running'",
                params![
                    status.as_str(),
                    final_elapsed as i64,
                    now.to_rfc3339(),
                    notes,
                    existing.id,
                ],
            )?;

            if changed == 1 {
                if input.completed
                    && final_elapsed >= 30
                    && let Some(ref hid) = existing.habit_id
                {
                    habit_checkin_updated =
                        self.apply_focus_to_habit_in_tx(hid, final_elapsed, today)?;
                }
                self.bump_revision()?;
            }
            Ok(())
        })?;

        let updated = self.get_focus_session(&input.id)?;
        Ok(FinishFocusResult {
            session: self.hydrate_focus_session(updated)?,
            habit_checkin_updated,
        })
    }

    pub fn log_focus_session(
        &self,
        input: LogFocusInput,
        today: NaiveDate,
    ) -> DomainResult<FinishFocusResult> {
        if input.duration_minutes == 0 || input.duration_minutes > 720 {
            return Err(DomainError::InvalidInput(
                "Duração da Sessão de foco deve estar entre 1 e 720 minutos".into(),
            ));
        }
        if input.task_id.is_some() && input.habit_id.is_some() {
            return Err(DomainError::InvalidInput(
                "Uma Sessão de foco pode ser vinculada a uma Tarefa ou a um Hábito, não ambos"
                    .into(),
            ));
        }

        let id = Uuid::new_v4().to_string();
        let mut habit_checkin_updated = None;

        self.with_immediate_tx(|| {
            if let Some(ref tid) = input.task_id {
                let task = self.get_task(tid)?;
                if task.deleted_at.is_some() {
                    return Err(DomainError::NotFound(format!("Tarefa {tid}")));
                }
            }
            if let Some(ref hid) = input.habit_id {
                let habit = self.get_habit(hid)?;
                if habit.deleted_at.is_some() {
                    return Err(DomainError::NotFound(format!("Hábito {hid}")));
                }
            }

            let secs = (input.duration_minutes as u32) * 60;
            let ended = Utc::now();
            let started = ended - Duration::seconds(secs as i64);

            self.conn.execute(
                "INSERT INTO focus_sessions (id, mode, status, planned_seconds, elapsed_seconds, started_at, ended_at, paused_at, paused_seconds, local_date, task_id, habit_id, notes)
                 VALUES (?1, ?2, 'completed', ?3, ?4, ?5, ?6, NULL, 0, ?7, ?8, ?9, ?10)",
                params![
                    id,
                    input.mode.as_str(),
                    if input.mode == FocusMode::Pomodoro { Some(secs as i64) } else { None },
                    secs as i64,
                    started.to_rfc3339(),
                    ended.to_rfc3339(),
                    today.format("%Y-%m-%d").to_string(),
                    input.task_id,
                    input.habit_id,
                    input.notes,
                ],
            )?;

            if let Some(ref hid) = input.habit_id {
                habit_checkin_updated = self.apply_focus_to_habit_in_tx(hid, secs, today)?;
            }

            self.bump_revision()?;
            Ok(())
        })?;

        let session = self.get_focus_session(&id)?;
        Ok(FinishFocusResult {
            session: self.hydrate_focus_session(session)?,
            habit_checkin_updated,
        })
    }

    pub fn get_active_focus_session(&self) -> DomainResult<Option<FocusSessionView>> {
        let session = self
            .conn
            .query_row(
                "SELECT id, mode, status, planned_seconds, elapsed_seconds, started_at, ended_at, paused_at, paused_seconds, task_id, habit_id, notes
                 FROM focus_sessions WHERE status = 'running' ORDER BY started_at DESC LIMIT 1",
                [],
                row_to_focus_session,
            )
            .optional()?;
        match session {
            Some(s) => Ok(Some(self.hydrate_focus_session(s)?)),
            None => Ok(None),
        }
    }

    pub fn get_focus_overview(&self, today: NaiveDate) -> DomainResult<FocusOverview> {
        let active_session = self.get_active_focus_session()?;
        let settings = self.get_focus_settings()?;

        let week_start = today - Duration::days(6);
        let week_start_str = week_start.format("%Y-%m-%d").to_string();
        let today_str = today.format("%Y-%m-%d").to_string();

        let mut stmt = self.conn.prepare(
            "SELECT id, mode, status, planned_seconds, elapsed_seconds, started_at, ended_at, paused_at, paused_seconds, task_id, habit_id, notes, local_date
             FROM focus_sessions
             WHERE status != 'running'
               AND COALESCE(local_date, substr(started_at, 1, 10)) >= ?1
             ORDER BY started_at DESC",
        )?;
        let week_rows = stmt
            .query_map(params![week_start_str], |row| {
                let s = row_to_focus_session(row)?;
                let local_date: Option<String> = row.get(12)?;
                Ok((s, local_date))
            })?
            .collect::<Result<Vec<_>, _>>()?;

        let mut today_seconds = 0u64;
        let mut today_completed_sessions = 0usize;
        let mut week_seconds = 0u64;

        let mut area_map: HashMap<Option<String>, (String, u64, usize)> = HashMap::new();
        let mut project_map: HashMap<Option<String>, (String, u64, usize)> = HashMap::new();

        for (s, local_date) in &week_rows {
            let secs = s.elapsed_seconds as u64;
            let day_str = local_date.clone().unwrap_or_else(|| {
                s.started_at
                    .with_timezone(&Local)
                    .format("%Y-%m-%d")
                    .to_string()
            });
            if day_str < week_start_str || day_str > today_str {
                continue;
            }
            week_seconds += secs;
            if day_str == today_str {
                today_seconds += secs;
                if s.status == FocusStatus::Completed {
                    today_completed_sessions += 1;
                }
            }

            let view = self.hydrate_focus_session(s.clone())?;
            let (proj_id, area_id) = self.resolve_session_lineage(s);
            let area_label = view
                .area_name
                .clone()
                .unwrap_or_else(|| "Sem área".to_string());
            let ae = area_map
                .entry(area_id)
                .or_insert_with(|| (area_label, 0, 0));
            ae.1 += secs;
            ae.2 += 1;

            if let Some(ref pname) = view.project_name {
                let pe = project_map
                    .entry(proj_id)
                    .or_insert_with(|| (pname.clone(), 0, 0));
                pe.1 += secs;
                pe.2 += 1;
            }
        }

        let mut by_area: Vec<FocusBreakdownItem> = area_map
            .into_iter()
            .map(|(id, (name, seconds, sessions))| FocusBreakdownItem {
                id,
                name,
                seconds,
                sessions,
            })
            .collect();
        by_area.sort_by_key(|a| std::cmp::Reverse(a.seconds));

        let mut by_project: Vec<FocusBreakdownItem> = project_map
            .into_iter()
            .map(|(id, (name, seconds, sessions))| FocusBreakdownItem {
                id,
                name,
                seconds,
                sessions,
            })
            .collect();
        by_project.sort_by_key(|a| std::cmp::Reverse(a.seconds));

        let mut recent_stmt = self.conn.prepare(
            "SELECT id, mode, status, planned_seconds, elapsed_seconds, started_at, ended_at, paused_at, paused_seconds, task_id, habit_id, notes
             FROM focus_sessions WHERE status != 'running'
             ORDER BY started_at DESC LIMIT 20",
        )?;
        let recent_raw = recent_stmt
            .query_map([], row_to_focus_session)?
            .collect::<Result<Vec<_>, _>>()?;
        let mut recent_sessions = Vec::with_capacity(recent_raw.len());
        for s in recent_raw {
            recent_sessions.push(self.hydrate_focus_session(s)?);
        }

        Ok(FocusOverview {
            active_session,
            settings,
            today_seconds,
            today_completed_sessions,
            week_seconds,
            by_area,
            by_project,
            recent_sessions,
        })
    }

    fn get_focus_session(&self, id: &str) -> DomainResult<FocusSession> {
        self.conn
            .query_row(
                "SELECT id, mode, status, planned_seconds, elapsed_seconds, started_at, ended_at, paused_at, paused_seconds, task_id, habit_id, notes
                 FROM focus_sessions WHERE id = ?1",
                params![id],
                row_to_focus_session,
            )
            .optional()?
            .ok_or_else(|| DomainError::NotFound(format!("Sessão de foco {id}")))
    }

    fn apply_focus_to_habit_in_tx(
        &self,
        habit_id: &str,
        elapsed_seconds: u32,
        today: NaiveDate,
    ) -> DomainResult<Option<crate::model::HabitCheckin>> {
        let Ok(habit) = self.get_habit(habit_id) else {
            return Ok(None);
        };
        if habit.deleted_at.is_some() || habit.archived {
            return Ok(None);
        }
        let delta = if habit.goal.is_time_minutes() {
            Some((elapsed_seconds as f64) / 60.0)
        } else if habit.goal.is_time_hours() {
            Some((elapsed_seconds as f64) / 3600.0)
        } else {
            None
        };

        if let Some(d) = delta {
            let ck = self.checkin_habit_in_tx(
                CheckinHabitInput {
                    habit_id: habit.id,
                    date: Some(today),
                    status: None,
                    value: None,
                    delta: Some(d),
                    notes: None,
                },
                today,
            )?;
            return Ok(Some(ck));
        }
        Ok(None)
    }

    fn resolve_session_lineage(&self, s: &FocusSession) -> (Option<String>, Option<String>) {
        if let Some(ref tid) = s.task_id
            && let Ok(task) = self.get_task(tid)
        {
            if let Some(ref pid) = task.project_id
                && let Ok(proj) = self.get_project(pid)
            {
                let area_id = if proj.area_id.is_some() {
                    proj.area_id.clone()
                } else if let Some(ref ppid) = proj.parent_project_id {
                    self.get_project(ppid).ok().and_then(|p| p.area_id)
                } else {
                    None
                };
                return (Some(proj.id), area_id);
            }
            return (None, task.area_id);
        }
        if let Some(ref hid) = s.habit_id
            && let Ok(habit) = self.get_habit(hid)
        {
            return (None, habit.area_id);
        }
        (None, None)
    }

    fn hydrate_focus_session(&self, session: FocusSession) -> DomainResult<FocusSessionView> {
        let mut target_label = None;
        let mut target_kind = None;
        let mut project_name = None;
        let mut area_name = None;

        if let Some(ref tid) = session.task_id
            && let Ok(task) = self.get_task(tid)
        {
            target_label = Some(task.title);
            target_kind = Some("task".into());
            if let Some(ref pid) = task.project_id
                && let Ok(proj) = self.get_project(pid)
            {
                if let Some(ref ppid) = proj.parent_project_id
                    && let Ok(parent) = self.get_project(ppid)
                {
                    project_name = Some(format!("{} / {}", parent.name, proj.name));
                    if let Some(ref aid) = parent.area_id
                        && let Ok(area) = self.get_area(aid)
                    {
                        area_name = Some(area.name);
                    }
                } else {
                    project_name = Some(proj.name);
                    if let Some(ref aid) = proj.area_id
                        && let Ok(area) = self.get_area(aid)
                    {
                        area_name = Some(area.name);
                    }
                }
            } else if let Some(ref aid) = task.area_id
                && let Ok(area) = self.get_area(aid)
            {
                area_name = Some(area.name);
            }
        } else if let Some(ref hid) = session.habit_id
            && let Ok(habit) = self.get_habit(hid)
        {
            target_label = Some(habit.name);
            target_kind = Some("habit".into());
            if let Some(ref aid) = habit.area_id
                && let Ok(area) = self.get_area(aid)
            {
                area_name = Some(area.name);
            }
        }

        Ok(FocusSessionView {
            session,
            target_label,
            target_kind,
            project_name,
            area_name,
        })
    }
}

fn compute_effective_elapsed(session: &FocusSession, now: DateTime<Utc>) -> u32 {
    let end_ref = session.paused_at.unwrap_or(now);
    let wall = (end_ref - session.started_at).num_seconds().max(0) as u32;
    wall.saturating_sub(session.paused_seconds)
}

fn parse_dt(s: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(s)
        .map(|d| d.with_timezone(&Utc))
        .unwrap_or_else(|_| Utc::now())
}

fn row_to_focus_session(row: &Row<'_>) -> rusqlite::Result<FocusSession> {
    let planned: Option<i64> = row.get(3)?;
    let ended: Option<String> = row.get(6)?;
    let paused: Option<String> = row.get(7)?;
    Ok(FocusSession {
        id: row.get(0)?,
        mode: FocusMode::from_db(&row.get::<_, String>(1)?),
        status: FocusStatus::from_db(&row.get::<_, String>(2)?),
        planned_seconds: planned.map(|v| v as u32),
        elapsed_seconds: row.get::<_, i64>(4)? as u32,
        started_at: parse_dt(&row.get::<_, String>(5)?),
        ended_at: ended.as_deref().map(parse_dt),
        paused_at: paused.as_deref().map(parse_dt),
        paused_seconds: row.get::<_, i64>(8).unwrap_or(0).max(0) as u32,
        task_id: row.get(9)?,
        habit_id: row.get(10)?,
        notes: row.get(11)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{CheckinStatus, CreateHabitInput, HabitGoal};

    #[test]
    fn finish_focus_session_is_idempotent_and_does_not_double_credit() {
        let store = TaskStore::open_in_memory().unwrap();
        let today = NaiveDate::from_ymd_opt(2026, 11, 30).unwrap();

        let habit = store
            .create_habit(CreateHabitInput {
                name: "Leitura diária".into(),
                goal: HabitGoal::Quantitative {
                    target: 30.0,
                    unit: "min".into(),
                },
                ..Default::default()
            })
            .unwrap();

        // Backdate started_at by 10 minutes so wall-clock cap allows 60s
        let started = store
            .start_focus_session(
                StartFocusInput {
                    mode: FocusMode::Pomodoro,
                    planned_minutes: Some(25),
                    habit_id: Some(habit.id.clone()),
                    ..Default::default()
                },
                today,
            )
            .unwrap();
        let ten_min_ago = (Utc::now() - Duration::minutes(10)).to_rfc3339();
        store
            .conn
            .execute(
                "UPDATE focus_sessions SET started_at = ?1 WHERE id = ?2",
                params![ten_min_ago, started.session.id],
            )
            .unwrap();

        let first = store
            .finish_focus_session(
                FinishFocusInput {
                    id: started.session.id.clone(),
                    elapsed_seconds: 60,
                    completed: true,
                    notes: None,
                },
                today,
            )
            .unwrap();
        assert_eq!(first.habit_checkin_updated.as_ref().unwrap().value, 1.0);

        // Calling finish a second time must be a no-op!
        let second = store
            .finish_focus_session(
                FinishFocusInput {
                    id: started.session.id,
                    elapsed_seconds: 60,
                    completed: true,
                    notes: None,
                },
                today,
            )
            .unwrap();
        assert!(second.habit_checkin_updated.is_none());
        let ck = store.get_habit_checkin(&habit.id, today).unwrap().unwrap();
        assert_eq!(ck.value, 1.0);
        assert_eq!(ck.status, CheckinStatus::Partial);
    }

    #[test]
    fn meters_habit_does_not_receive_focus_minutes() {
        let store = TaskStore::open_in_memory().unwrap();
        let today = NaiveDate::from_ymd_opt(2026, 11, 30).unwrap();
        let habit = store
            .create_habit(CreateHabitInput {
                name: "Natação".into(),
                goal: HabitGoal::Quantitative {
                    target: 1000.0,
                    unit: "m".into(),
                },
                ..Default::default()
            })
            .unwrap();

        let res = store
            .log_focus_session(
                LogFocusInput {
                    mode: FocusMode::Stopwatch,
                    duration_minutes: 30,
                    task_id: None,
                    habit_id: Some(habit.id.clone()),
                    notes: String::new(),
                },
                today,
            )
            .unwrap();
        assert!(res.habit_checkin_updated.is_none());
    }

    #[test]
    fn pomodoro_caps_elapsed_to_planned_seconds_after_sleep() {
        let store = TaskStore::open_in_memory().unwrap();
        let today = NaiveDate::from_ymd_opt(2026, 11, 30).unwrap();
        let habit = store
            .create_habit(CreateHabitInput {
                name: "Leitura".into(),
                goal: HabitGoal::Quantitative {
                    target: 30.0,
                    unit: "min".into(),
                },
                ..Default::default()
            })
            .unwrap();

        let started = store
            .start_focus_session(
                StartFocusInput {
                    mode: FocusMode::Pomodoro,
                    planned_minutes: Some(25),
                    habit_id: Some(habit.id.clone()),
                    ..Default::default()
                },
                today,
            )
            .unwrap();
        // Simulate MacBook closed for 3 hours
        let three_hours_ago = (Utc::now() - Duration::hours(3)).to_rfc3339();
        store
            .conn
            .execute(
                "UPDATE focus_sessions SET started_at = ?1 WHERE id = ?2",
                params![three_hours_ago, started.session.id],
            )
            .unwrap();

        let finished = store
            .finish_focus_session(
                FinishFocusInput {
                    id: started.session.id,
                    elapsed_seconds: 10800,
                    completed: true,
                    notes: None,
                },
                today,
            )
            .unwrap();
        assert_eq!(finished.session.session.elapsed_seconds, 25 * 60);
        assert_eq!(finished.habit_checkin_updated.unwrap().value, 25.0);
    }
}
