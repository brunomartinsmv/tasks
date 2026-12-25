use std::collections::HashMap;

use chrono::{Datelike, Duration, Local, NaiveDate, Utc};
use rusqlite::{OptionalExtension, Row, params};
use uuid::Uuid;

use crate::error::{DomainError, DomainResult};
use crate::model::{
    CheckinHabitInput, CheckinStatus, CreateHabitInput, Habit, HabitCheckin, HabitDayState,
    HabitFrequency, HabitGoal, HabitWithStats, UpdateHabitInput,
};
use crate::store::{TaskStore, parse_date_col, parse_dt, parse_opt_dt};

impl TaskStore {
    pub fn create_habit(&self, input: CreateHabitInput) -> DomainResult<Habit> {
        let name = input.name.trim();
        if name.is_empty() {
            return Err(DomainError::InvalidInput(
                "Nome do Hábito não pode ser vazio".into(),
            ));
        }
        validate_habit_frequency(&input.frequency)?;
        validate_habit_goal(&input.goal)?;

        let id = Uuid::new_v4().to_string();
        let now = Utc::now();
        let freq_json = serde_json::to_string(&input.frequency)?;
        let goal_json = serde_json::to_string(&input.goal)?;

        self.with_immediate_tx(|| {
            if let Some(ref aid) = input.area_id {
                let area = self.get_area(aid)?;
                if area.deleted_at.is_some() {
                    return Err(DomainError::NotFound(format!("Área {aid}")));
                }
            }
            let position = self.next_position("habits")?;
            self.conn.execute(
                "INSERT INTO habits (id, name, notes, area_id, frequency_json, goal_json, archived, position, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, 0, ?7, ?8, ?9)",
                params![
                    id,
                    name,
                    input.notes,
                    input.area_id,
                    freq_json,
                    goal_json,
                    position,
                    now.to_rfc3339(),
                    now.to_rfc3339(),
                ],
            )?;
            self.bump_revision()?;
            Ok(())
        })?;
        self.get_habit(&id)
    }

    pub fn update_habit(&self, id: &str, input: UpdateHabitInput) -> DomainResult<Habit> {
        self.with_immediate_tx(|| {
            let existing = self.get_habit(id)?;
            let name = match input.name {
                Some(n) => {
                    let t = n.trim().to_string();
                    if t.is_empty() {
                        return Err(DomainError::InvalidInput(
                            "Nome do Hábito não pode ser vazio".into(),
                        ));
                    }
                    t
                }
                None => existing.name,
            };
            let notes = input.notes.unwrap_or(existing.notes);
            let area_id = match input.area_id {
                Some(a) => {
                    if let Some(ref aid) = a {
                        let area = self.get_area(aid)?;
                        if area.deleted_at.is_some() {
                            return Err(DomainError::NotFound(format!("Área {aid}")));
                        }
                    }
                    a
                }
                None => existing.area_id,
            };
            let frequency = input.frequency.unwrap_or(existing.frequency);
            let goal = input.goal.unwrap_or(existing.goal);
            validate_habit_frequency(&frequency)?;
            validate_habit_goal(&goal)?;
            let archived = input.archived.unwrap_or(existing.archived);

            let now = Utc::now().to_rfc3339();
            self.conn.execute(
                "UPDATE habits
                 SET name = ?1, notes = ?2, area_id = ?3, frequency_json = ?4, goal_json = ?5, archived = ?6, updated_at = ?7
                 WHERE id = ?8",
                params![
                    name,
                    notes,
                    area_id,
                    serde_json::to_string(&frequency)?,
                    serde_json::to_string(&goal)?,
                    if archived { 1 } else { 0 },
                    now,
                    id,
                ],
            )?;
            self.bump_revision()?;
            Ok(())
        })?;
        self.get_habit(id)
    }

    pub fn soft_delete_habit(&self, id: &str) -> DomainResult<()> {
        self.with_immediate_tx(|| {
            let now = Utc::now().to_rfc3339();
            let changed = self.conn.execute(
                "UPDATE habits SET deleted_at = ?1, deleted_batch_id = NULL, updated_at = ?1 WHERE id = ?2 AND deleted_at IS NULL",
                params![now, id],
            )?;
            if changed == 0 {
                return Err(DomainError::NotFound(format!("Hábito {id}")));
            }
            self.bump_revision()?;
            Ok(())
        })
    }

    pub fn restore_habit(&self, id: &str) -> DomainResult<Habit> {
        self.with_immediate_tx(|| {
            let existing = self.get_habit(id)?;
            // If parent area is in trash, clear area_id so restored habit is visible
            let area_alive = match &existing.area_id {
                Some(aid) => self.entity_is_alive("areas", aid)?,
                None => true,
            };
            let now = Utc::now().to_rfc3339();
            if area_alive {
                self.conn.execute(
                    "UPDATE habits SET deleted_at = NULL, deleted_batch_id = NULL, updated_at = ?1 WHERE id = ?2",
                    params![now, id],
                )?;
            } else {
                self.conn.execute(
                    "UPDATE habits SET deleted_at = NULL, deleted_batch_id = NULL, area_id = NULL, updated_at = ?1 WHERE id = ?2",
                    params![now, id],
                )?;
            }
            self.bump_revision()?;
            Ok(())
        })?;
        self.get_habit(id)
    }

    pub fn purge_habit(&self, id: &str) -> DomainResult<()> {
        self.with_immediate_tx(|| {
            let changed = self.conn.execute(
                "DELETE FROM habits WHERE id = ?1 AND deleted_at IS NOT NULL",
                params![id],
            )?;
            if changed == 0 {
                return Err(DomainError::Conflict(format!(
                    "Hábito {id} não está na Lixeira (pode ter sido restaurado)"
                )));
            }
            self.bump_revision()?;
            Ok(())
        })
    }

    pub fn list_deleted_habit_checkins(&self) -> DomainResult<Vec<HabitCheckin>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, habit_id, date, status, value, notes, updated_at
             FROM habit_checkins WHERE deleted_at IS NOT NULL ORDER BY deleted_at DESC",
        )?;
        let rows = stmt
            .query_map([], row_to_checkin)?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn restore_habit_checkin(&self, id: &str) -> DomainResult<HabitCheckin> {
        self.with_immediate_tx(|| {
            let habit_id: String = self
                .conn
                .query_row(
                    "SELECT habit_id FROM habit_checkins WHERE id = ?1 AND deleted_at IS NOT NULL",
                    params![id],
                    |r| r.get(0),
                )
                .optional()?
                .ok_or_else(|| DomainError::NotFound(format!("Check-in {id}")))?;
            let habit = self.get_habit(&habit_id)?;
            if habit.deleted_at.is_some() {
                return Err(DomainError::Conflict(
                    "Restaure o Hábito antes de restaurar este Check-in".into(),
                ));
            }
            let now = Utc::now().to_rfc3339();
            self.conn.execute(
                "UPDATE habit_checkins SET deleted_at = NULL, updated_at = ?1 WHERE id = ?2",
                params![now, id],
            )?;
            self.bump_revision()?;
            Ok(())
        })?;
        self.conn
            .query_row(
                "SELECT id, habit_id, date, status, value, notes, updated_at
                 FROM habit_checkins WHERE id = ?1 AND deleted_at IS NULL",
                params![id],
                row_to_checkin,
            )
            .optional()?
            .ok_or_else(|| DomainError::NotFound(format!("Check-in {id}")))
    }

    pub fn purge_habit_checkin(&self, id: &str) -> DomainResult<()> {
        self.with_immediate_tx(|| {
            let changed = self.conn.execute(
                "DELETE FROM habit_checkins WHERE id = ?1 AND deleted_at IS NOT NULL",
                params![id],
            )?;
            if changed == 0 {
                return Err(DomainError::Conflict(format!(
                    "Check-in {id} não está na Lixeira (pode ter sido restaurado)"
                )));
            }
            self.bump_revision()?;
            Ok(())
        })
    }

    pub fn get_habit(&self, id: &str) -> DomainResult<Habit> {
        self.conn
            .query_row(
                "SELECT id, name, notes, area_id, frequency_json, goal_json, archived, position, created_at, updated_at, deleted_at
                 FROM habits WHERE id = ?1",
                params![id],
                row_to_habit,
            )
            .optional()?
            .ok_or_else(|| DomainError::NotFound(format!("Hábito {id}")))
    }

    pub fn list_habits_raw(&self, include_archived: bool) -> DomainResult<Vec<Habit>> {
        let sql = if include_archived {
            "SELECT id, name, notes, area_id, frequency_json, goal_json, archived, position, created_at, updated_at, deleted_at
             FROM habits
             WHERE deleted_at IS NULL
               AND (area_id IS NULL OR area_id IN (SELECT id FROM areas WHERE deleted_at IS NULL))
             ORDER BY archived ASC, position ASC, created_at ASC"
        } else {
            "SELECT id, name, notes, area_id, frequency_json, goal_json, archived, position, created_at, updated_at, deleted_at
             FROM habits
             WHERE deleted_at IS NULL AND archived = 0
               AND (area_id IS NULL OR area_id IN (SELECT id FROM areas WHERE deleted_at IS NULL))
             ORDER BY position ASC, created_at ASC"
        };
        let mut stmt = self.conn.prepare(sql)?;
        let rows = stmt
            .query_map([], row_to_habit)?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn list_deleted_habits(&self) -> DomainResult<Vec<Habit>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, name, notes, area_id, frequency_json, goal_json, archived, position, created_at, updated_at, deleted_at
             FROM habits WHERE deleted_at IS NOT NULL ORDER BY deleted_at DESC",
        )?;
        let rows = stmt
            .query_map([], row_to_habit)?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn checkin_habit(
        &self,
        input: CheckinHabitInput,
        today: NaiveDate,
    ) -> DomainResult<HabitCheckin> {
        self.with_immediate_tx(|| self.checkin_habit_in_tx(input, today))
    }

    pub(crate) fn checkin_habit_in_tx(
        &self,
        input: CheckinHabitInput,
        today: NaiveDate,
    ) -> DomainResult<HabitCheckin> {
        let habit = self.get_habit(&input.habit_id)?;
        if habit.deleted_at.is_some() {
            return Err(DomainError::InvalidInput(
                "Não é possível registrar Check-in de um Hábito na Lixeira".into(),
            ));
        }
        if habit.archived {
            return Err(DomainError::InvalidInput(
                "Não é possível registrar Check-in de um Hábito arquivado".into(),
            ));
        }

        let date = input.date.unwrap_or(today);
        if date > today {
            return Err(DomainError::InvalidInput(
                "Não é possível registrar Check-in em data futura".into(),
            ));
        }

        let date_str = date.format("%Y-%m-%d").to_string();
        let existing = self.get_habit_checkin(&habit.id, date)?;
        let prev_val = existing.as_ref().map(|c| c.value).unwrap_or(0.0);

        let (status, value) = match input.status {
            Some(CheckinStatus::Skipped) => (CheckinStatus::Skipped, prev_val),
            explicit_status => match &habit.goal {
                HabitGoal::Binary => {
                    let st = explicit_status.unwrap_or(CheckinStatus::Done);
                    let val = if st == CheckinStatus::Done { 1.0 } else { 0.0 };
                    (st, val)
                }
                HabitGoal::Quantitative { target, .. } => {
                    let next_val = if let Some(v) = input.value {
                        if !v.is_finite() || v < 0.0 {
                            return Err(DomainError::InvalidInput(
                                "Valor de Check-in inválido".into(),
                            ));
                        }
                        v
                    } else if let Some(d) = input.delta {
                        if !d.is_finite() {
                            return Err(DomainError::InvalidInput(
                                "Incremento de Check-in inválido".into(),
                            ));
                        }
                        (prev_val + d).max(0.0)
                    } else if explicit_status == Some(CheckinStatus::Done) {
                        *target
                    } else {
                        prev_val + 1.0
                    };
                    let rounded = (next_val * 100.0).round() / 100.0;
                    let st = explicit_status.unwrap_or(if rounded + 1e-6 >= *target {
                        CheckinStatus::Done
                    } else {
                        CheckinStatus::Partial
                    });
                    (st, rounded)
                }
            },
        };

        let notes = input
            .notes
            .unwrap_or_else(|| existing.as_ref().map(|c| c.notes.clone()).unwrap_or_default());
        let now = Utc::now();

        let candidate_id = existing
            .as_ref()
            .map(|c| c.id.clone())
            .unwrap_or_else(|| Uuid::new_v4().to_string());

        let persisted_id: String = self.conn.query_row(
            "INSERT INTO habit_checkins (id, habit_id, date, status, value, notes, updated_at, deleted_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, NULL)
             ON CONFLICT(habit_id, date) DO UPDATE SET
               status = excluded.status,
               value = excluded.value,
               notes = excluded.notes,
               updated_at = excluded.updated_at,
               deleted_at = NULL
             RETURNING id",
            params![
                candidate_id,
                habit.id,
                date_str,
                status.as_str(),
                value,
                notes,
                now.to_rfc3339(),
            ],
            |r| r.get(0),
        )?;
        self.bump_revision()?;

        Ok(HabitCheckin {
            id: persisted_id,
            habit_id: habit.id,
            date,
            status,
            value,
            notes,
            updated_at: now,
        })
    }

    /// Soft-deletes a check-in for a given habit and date (ADR-0004 compliant).
    pub fn clear_habit_checkin(&self, habit_id: &str, date: NaiveDate) -> DomainResult<()> {
        self.with_immediate_tx(|| {
            let habit = self.get_habit(habit_id)?;
            if habit.deleted_at.is_some() {
                return Err(DomainError::NotFound(format!("Hábito {habit_id}")));
            }
            let date_str = date.format("%Y-%m-%d").to_string();
            let now = Utc::now().to_rfc3339();
            self.conn.execute(
                "UPDATE habit_checkins SET deleted_at = ?1, updated_at = ?1
                 WHERE habit_id = ?2 AND date = ?3 AND deleted_at IS NULL",
                params![now, habit_id, date_str],
            )?;
            self.bump_revision()?;
            Ok(())
        })
    }

    pub fn get_habit_checkin(
        &self,
        habit_id: &str,
        date: NaiveDate,
    ) -> DomainResult<Option<HabitCheckin>> {
        let date_str = date.format("%Y-%m-%d").to_string();
        let row = self
            .conn
            .query_row(
                "SELECT id, habit_id, date, status, value, notes, updated_at
                 FROM habit_checkins WHERE habit_id = ?1 AND date = ?2 AND deleted_at IS NULL",
                params![habit_id, date_str],
                row_to_checkin,
            )
            .optional()?;
        Ok(row)
    }

    pub fn list_habits_with_stats(
        &self,
        today: NaiveDate,
        include_archived: bool,
    ) -> DomainResult<Vec<HabitWithStats>> {
        let habits = self.list_habits_raw(include_archived)?;
        let mut results = Vec::with_capacity(habits.len());
        for habit in habits {
            let checkins = self.list_checkins_for_habit(&habit.id)?;
            results.push(compute_habit_stats(habit, &checkins, today));
        }
        Ok(results)
    }

    pub fn list_habits_for_today(&self, today: NaiveDate) -> DomainResult<Vec<HabitWithStats>> {
        let all = self.list_habits_with_stats(today, false)?;
        Ok(all.into_iter().filter(|h| h.due_today).collect())
    }

    fn list_checkins_for_habit(&self, habit_id: &str) -> DomainResult<Vec<HabitCheckin>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, habit_id, date, status, value, notes, updated_at
             FROM habit_checkins WHERE habit_id = ?1 AND deleted_at IS NULL ORDER BY date ASC",
        )?;
        let rows = stmt
            .query_map(params![habit_id], row_to_checkin)?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }
}

fn validate_habit_frequency(freq: &HabitFrequency) -> DomainResult<()> {
    match freq {
        HabitFrequency::Daily => Ok(()),
        HabitFrequency::Weekdays { weekdays } => {
            if weekdays.is_empty() || weekdays.iter().any(|d| !(1..=7).contains(d)) {
                return Err(DomainError::InvalidInput(
                    "Dias da semana do Hábito devem estar entre 1 (segunda) e 7 (domingo)".into(),
                ));
            }
            Ok(())
        }
        HabitFrequency::TimesPerWeek { target } => {
            if !(1..=7).contains(target) {
                return Err(DomainError::InvalidInput(
                    "Meta semanal do Hábito deve estar entre 1 e 7 vezes por semana".into(),
                ));
            }
            Ok(())
        }
    }
}

fn validate_habit_goal(goal: &HabitGoal) -> DomainResult<()> {
    match goal {
        HabitGoal::Binary => Ok(()),
        HabitGoal::Quantitative { target, unit } => {
            if *target <= 0.0 || !target.is_finite() {
                return Err(DomainError::InvalidInput(
                    "Meta quantitativa do Hábito deve ser maior que zero".into(),
                ));
            }
            if unit.trim().is_empty() {
                return Err(DomainError::InvalidInput(
                    "Unidade da meta quantitativa do Hábito não pode ser vazia".into(),
                ));
            }
            Ok(())
        }
    }
}

fn is_scheduled_on(freq: &HabitFrequency, date: NaiveDate) -> bool {
    match freq {
        HabitFrequency::Daily | HabitFrequency::TimesPerWeek { .. } => true,
        HabitFrequency::Weekdays { weekdays } => {
            let iso = date.weekday().number_from_monday() as u8;
            weekdays.contains(&iso)
        }
    }
}

fn week_start_monday(date: NaiveDate) -> NaiveDate {
    let offset = date.weekday().num_days_from_monday() as i64;
    date - Duration::days(offset)
}

fn compute_habit_stats(
    habit: Habit,
    checkins: &[HabitCheckin],
    today: NaiveDate,
) -> HabitWithStats {
    let by_date: HashMap<NaiveDate, &HabitCheckin> = checkins.iter().map(|c| (c.date, c)).collect();
    let today_checkin = by_date.get(&today).copied().cloned();

    let monday = week_start_monday(today);
    let mut week_done = 0usize;
    let mut week_scheduled = 0usize;
    for offset in 0..7 {
        let d = monday + Duration::days(offset);
        if is_scheduled_on(&habit.frequency, d) {
            week_scheduled += 1;
        }
        if by_date.get(&d).is_some_and(|c| c.status == CheckinStatus::Done) {
            week_done += 1;
        }
    }

    let week_target = match &habit.frequency {
        HabitFrequency::Daily => 7,
        HabitFrequency::Weekdays { .. } => week_scheduled.max(1),
        HabitFrequency::TimesPerWeek { target } => *target as usize,
    };

    let due_today = match &habit.frequency {
        HabitFrequency::Daily => true,
        HabitFrequency::Weekdays { .. } => is_scheduled_on(&habit.frequency, today),
        HabitFrequency::TimesPerWeek { target } => {
            week_done < *target as usize || today_checkin.is_some()
        }
    };

    let (current_streak, best_streak) = match &habit.frequency {
        HabitFrequency::TimesPerWeek { target } => {
            compute_weekly_streaks(&by_date, *target as usize, today)
        }
        _ => compute_daily_streaks(&habit.frequency, &by_date, today),
    };

    // Last 30 days completion rate (using local date for created_at; today still in progress does not penalize)
    let created_day = habit.created_at.with_timezone(&Local).date_naive();
    let start_30 = (today - Duration::days(29)).max(created_day).min(today);
    let mut sched_30 = 0usize;
    let mut done_30 = 0usize;
    let mut cursor = start_30;
    while cursor <= today {
        let ck = by_date.get(&cursor).copied();
        if is_scheduled_on(&habit.frequency, cursor) {
            let is_today_pending = cursor == today
                && !ck.is_some_and(|c| matches!(c.status, CheckinStatus::Done | CheckinStatus::Skipped));
            if ck.is_some_and(|c| c.status == CheckinStatus::Skipped) || is_today_pending {
                // Skipped or today still in progress does not penalize rate
            } else {
                sched_30 += 1;
                if ck.is_some_and(|c| c.status == CheckinStatus::Done) {
                    done_30 += 1;
                }
            }
        }
        cursor += Duration::days(1);
    }
    let completion_rate_30d = match &habit.frequency {
        HabitFrequency::TimesPerWeek { target } => {
            let days = ((today - start_30).num_days() + 1).max(1) as f64;
            let expected = (days / 7.0) * (*target as f64);
            if expected > 0.0 {
                ((done_30 as f64 / expected) * 100.0).min(100.0).round()
            } else {
                0.0
            }
        }
        _ => {
            if sched_30 > 0 {
                ((done_30 as f64 / sched_30 as f64) * 100.0).round()
            } else {
                0.0
            }
        }
    };

    let mut recent_days = Vec::with_capacity(14);
    for offset in (0..14).rev() {
        let d = today - Duration::days(offset);
        let ck = by_date.get(&d).copied();
        recent_days.push(HabitDayState {
            date: d,
            scheduled: is_scheduled_on(&habit.frequency, d),
            status: ck.map(|c| c.status),
            value: ck.map(|c| c.value).unwrap_or(0.0),
        });
    }

    HabitWithStats {
        habit,
        due_today,
        today_checkin,
        current_streak,
        best_streak,
        completion_rate_30d,
        week_done,
        week_target,
        recent_days,
    }
}

fn compute_daily_streaks(
    freq: &HabitFrequency,
    by_date: &HashMap<NaiveDate, &HabitCheckin>,
    today: NaiveDate,
) -> (usize, usize) {
    let Some(&earliest) = by_date.keys().min() else {
        return (0, 0);
    };
    // If today is scheduled and not yet Done or Skipped (e.g., None or Partial),
    // start walking backwards from yesterday so partial progress today never breaks the streak.
    let mut current = 0usize;
    let mut cursor = today;
    if is_scheduled_on(freq, today)
        && !matches!(
            by_date.get(&today).map(|c| c.status),
            Some(CheckinStatus::Done | CheckinStatus::Skipped)
        )
    {
        cursor -= Duration::days(1);
    }
    while cursor >= earliest {
        if !is_scheduled_on(freq, cursor) {
            cursor -= Duration::days(1);
            continue;
        }
        match by_date.get(&cursor).map(|c| c.status) {
            Some(CheckinStatus::Done) => {
                current += 1;
                cursor -= Duration::days(1);
            }
            Some(CheckinStatus::Skipped) => {
                cursor -= Duration::days(1);
            }
            _ => break,
        }
    }

    let mut best = current;
    let mut run = 0usize;
    let mut d = earliest;
    while d <= today {
        if is_scheduled_on(freq, d) {
            match by_date.get(&d).map(|c| c.status) {
                Some(CheckinStatus::Done) => {
                    run += 1;
                    best = best.max(run);
                }
                Some(CheckinStatus::Skipped) => {}
                _ if d == today => {}
                _ => run = 0,
            }
        }
        d += Duration::days(1);
    }

    (current, best)
}

fn compute_weekly_streaks(
    by_date: &HashMap<NaiveDate, &HabitCheckin>,
    target: usize,
    today: NaiveDate,
) -> (usize, usize) {
    let Some(&earliest) = by_date.keys().min() else {
        return (0, 0);
    };
    let this_monday = week_start_monday(today);
    let earliest_monday = week_start_monday(earliest);
    let count_week = |monday: NaiveDate| -> usize {
        (0..7)
            .filter(|o| {
                by_date
                    .get(&(monday + Duration::days(*o)))
                    .is_some_and(|c| c.status == CheckinStatus::Done)
            })
            .count()
    };

    let mut current = 0usize;
    let mut wk = this_monday;
    if count_week(wk) >= target {
        current += 1;
    }
    wk -= Duration::days(7);
    while wk >= earliest_monday {
        if count_week(wk) >= target {
            current += 1;
            wk -= Duration::days(7);
        } else {
            break;
        }
    }

    let mut best = current;
    let mut run = 0usize;
    let mut w = earliest_monday;
    while w <= this_monday {
        if count_week(w) >= target {
            run += 1;
            best = best.max(run);
        } else if w < this_monday {
            run = 0;
        }
        w += Duration::days(7);
    }

    (current, best)
}

fn row_to_habit(row: &Row<'_>) -> rusqlite::Result<Habit> {
    let freq_json: String = row.get(4)?;
    let goal_json: String = row.get(5)?;
    let frequency: HabitFrequency = serde_json::from_str(&freq_json).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(4, rusqlite::types::Type::Text, Box::new(e))
    })?;
    let goal: HabitGoal = serde_json::from_str(&goal_json).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(5, rusqlite::types::Type::Text, Box::new(e))
    })?;
    let deleted_at: Option<String> = row.get(10)?;

    Ok(Habit {
        id: row.get(0)?,
        name: row.get(1)?,
        notes: row.get(2)?,
        area_id: row.get(3)?,
        frequency,
        goal,
        archived: row.get::<_, i64>(6)? != 0,
        position: row.get(7)?,
        created_at: parse_dt(&row.get::<_, String>(8)?, 8)?,
        updated_at: parse_dt(&row.get::<_, String>(9)?, 9)?,
        deleted_at: parse_opt_dt(deleted_at, 10)?,
    })
}

fn row_to_checkin(row: &Row<'_>) -> rusqlite::Result<HabitCheckin> {
    let date_str: String = row.get(2)?;
    let date = parse_date_col(&date_str, 2)?;
    Ok(HabitCheckin {
        id: row.get(0)?,
        habit_id: row.get(1)?,
        date,
        status: CheckinStatus::from_db(&row.get::<_, String>(3)?),
        value: row.get(4)?,
        notes: row.get(5)?,
        updated_at: parse_dt(&row.get::<_, String>(6)?, 6)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skipped_day_preserves_streak_without_incrementing() {
        let store = TaskStore::open_in_memory().unwrap();
        let h = store
            .create_habit(CreateHabitInput {
                name: "Ler".into(),
                ..Default::default()
            })
            .unwrap();

        let d1 = NaiveDate::from_ymd_opt(2026, 11, 28).unwrap();
        let d2 = NaiveDate::from_ymd_opt(2026, 11, 29).unwrap();
        let d3 = NaiveDate::from_ymd_opt(2026, 11, 30).unwrap();

        for (d, st) in [
            (d1, CheckinStatus::Done),
            (d2, CheckinStatus::Skipped),
            (d3, CheckinStatus::Done),
        ] {
            store
                .checkin_habit(
                    CheckinHabitInput {
                        habit_id: h.id.clone(),
                        date: Some(d),
                        status: Some(st),
                        value: None,
                        delta: None,
                        notes: None,
                    },
                    d3,
                )
                .unwrap();
        }

        let list = store.list_habits_with_stats(d3, false).unwrap();
        assert_eq!(list[0].current_streak, 2);
        assert_eq!(list[0].best_streak, 2);
    }

    #[test]
    fn partial_checkin_today_preserves_streak() {
        let store = TaskStore::open_in_memory().unwrap();
        let d1 = NaiveDate::from_ymd_opt(2026, 11, 28).unwrap();
        let d2 = NaiveDate::from_ymd_opt(2026, 11, 29).unwrap();
        let d3 = NaiveDate::from_ymd_opt(2026, 11, 30).unwrap();

        let h = store
            .create_habit(CreateHabitInput {
                name: "Beber água".into(),
                goal: HabitGoal::Quantitative {
                    target: 2.0,
                    unit: "L".into(),
                },
                ..Default::default()
            })
            .unwrap();

        for d in [d1, d2] {
            store
                .checkin_habit(
                    CheckinHabitInput {
                        habit_id: h.id.clone(),
                        date: Some(d),
                        status: Some(CheckinStatus::Done),
                        value: Some(2.0),
                        delta: None,
                        notes: None,
                    },
                    d3,
                )
                .unwrap();
        }
        // Partial progress today (0.5L of 2L) must NOT reset streak to 0!
        store
            .checkin_habit(
                CheckinHabitInput {
                    habit_id: h.id.clone(),
                    date: Some(d3),
                    status: None,
                    value: None,
                    delta: Some(0.5),
                    notes: None,
                },
                d3,
            )
            .unwrap();

        let list = store.list_habits_with_stats(d3, false).unwrap();
        assert_eq!(list[0].current_streak, 2);
        assert_eq!(list[0].today_checkin.as_ref().unwrap().status, CheckinStatus::Partial);
    }

    #[test]
    fn rejects_future_and_deleted_habit_checkins() {
        let store = TaskStore::open_in_memory().unwrap();
        let today = NaiveDate::from_ymd_opt(2026, 11, 30).unwrap();
        let tomorrow = NaiveDate::from_ymd_opt(2026, 12, 1).unwrap();
        let h = store
            .create_habit(CreateHabitInput {
                name: "Meditar".into(),
                ..Default::default()
            })
            .unwrap();

        let fut = store.checkin_habit(
            CheckinHabitInput {
                habit_id: h.id.clone(),
                date: Some(tomorrow),
                status: Some(CheckinStatus::Done),
                value: None,
                delta: None,
                notes: None,
            },
            today,
        );
        assert!(fut.is_err());

        store.soft_delete_habit(&h.id).unwrap();
        let del = store.checkin_habit(
            CheckinHabitInput {
                habit_id: h.id.clone(),
                date: Some(today),
                status: Some(CheckinStatus::Done),
                value: None,
                delta: None,
                notes: None,
            },
            today,
        );
        assert!(del.is_err());
    }

    #[test]
    fn recreating_cleared_checkin_returns_persisted_database_id() {
        let store = TaskStore::open_in_memory().unwrap();
        let today = NaiveDate::from_ymd_opt(2026, 12, 1).unwrap();
        let h = store
            .create_habit(CreateHabitInput {
                name: "Água".into(),
                ..Default::default()
            })
            .unwrap();

        let first = store
            .checkin_habit(
                CheckinHabitInput {
                    habit_id: h.id.clone(),
                    date: Some(today),
                    status: Some(CheckinStatus::Done),
                    value: None,
                    delta: None,
                    notes: None,
                },
                today,
            )
            .unwrap();
        store.clear_habit_checkin(&h.id, today).unwrap();
        let second = store
            .checkin_habit(
                CheckinHabitInput {
                    habit_id: h.id.clone(),
                    date: Some(today),
                    status: Some(CheckinStatus::Done),
                    value: None,
                    delta: None,
                    notes: None,
                },
                today,
            )
            .unwrap();
        assert_eq!(second.id, first.id);
        let fetched = store.get_habit_checkin(&h.id, today).unwrap().unwrap();
        assert_eq!(fetched.id, second.id);
    }

    #[test]
    fn corrupt_habit_json_and_checkin_date_return_database_error() {
        let store = TaskStore::open_in_memory().unwrap();
        let today = NaiveDate::from_ymd_opt(2026, 12, 1).unwrap();
        let h = store
            .create_habit(CreateHabitInput {
                name: "Leitura".into(),
                ..Default::default()
            })
            .unwrap();
        let ck = store
            .checkin_habit(
                CheckinHabitInput {
                    habit_id: h.id.clone(),
                    date: Some(today),
                    status: Some(CheckinStatus::Done),
                    value: None,
                    delta: None,
                    notes: None,
                },
                today,
            )
            .unwrap();

        store
            .conn
            .execute(
                "UPDATE habit_checkins SET date = 'bad-date' WHERE id = ?1",
                [&ck.id],
            )
            .unwrap();
        assert!(matches!(
            store.list_habits_with_stats(today, false),
            Err(DomainError::Database(_))
        ));

        store
            .conn
            .execute(
                "UPDATE habit_checkins SET date = ?1 WHERE id = ?2",
                params![today.format("%Y-%m-%d").to_string(), &ck.id],
            )
            .unwrap();
        store
            .conn
            .execute(
                "UPDATE habits SET frequency_json = '{corrupt' WHERE id = ?1",
                [&h.id],
            )
            .unwrap();
        assert!(matches!(
            store.get_habit(&h.id),
            Err(DomainError::Database(_))
        ));
    }
}
