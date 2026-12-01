use chrono::{Datelike, Duration, NaiveDate};

use crate::model::RecurrenceRule;

pub fn next_occurrence_date(
    rule: &RecurrenceRule,
    planned_date: Option<NaiveDate>,
    completed_on: NaiveDate,
) -> NaiveDate {
    let anchor = planned_date.unwrap_or(completed_on);

    match rule {
        RecurrenceRule::Daily => anchor.max(completed_on) + Duration::days(1),
        RecurrenceRule::IntervalDays { days } => {
            let step = (*days).max(1) as i64;
            let mut next = anchor + Duration::days(step);
            while next <= completed_on {
                next += Duration::days(step);
            }
            next
        }
        RecurrenceRule::AfterCompletionDays { days } => {
            let step = (*days).max(1) as i64;
            completed_on + Duration::days(step)
        }
        RecurrenceRule::Weekly { weekdays } => {
            let mut valid: Vec<u8> = weekdays
                .iter()
                .copied()
                .filter(|d| (1..=7).contains(d))
                .collect();
            valid.sort_unstable();
            valid.dedup();
            if valid.is_empty() {
                return anchor.max(completed_on) + Duration::days(7);
            }

            let start = anchor.max(completed_on);
            for offset in 1..=7 {
                let candidate = start + Duration::days(offset);
                let iso = candidate.weekday().number_from_monday() as u8;
                if valid.contains(&iso) {
                    return candidate;
                }
            }
            start + Duration::days(7)
        }
        RecurrenceRule::MonthlyDay { day } => {
            let target_day = (*day).clamp(1, 31) as u32;
            let start = anchor.max(completed_on);
            let mut year = start.year();
            let mut month = start.month();

            // Advance one month if target day in current month is already on or before `start`
            let this_month = clamped_month_date(year, month, target_day);
            if this_month > start {
                return this_month;
            }
            if month == 12 {
                year += 1;
                month = 1;
            } else {
                month += 1;
            }
            clamped_month_date(year, month, target_day)
        }
    }
}

pub fn clamped_month_date(year: i32, month: u32, target_day: u32) -> NaiveDate {
    let last_day = days_in_month(year, month);
    let day = target_day.min(last_day);
    NaiveDate::from_ymd_opt(year, month, day).expect("valid clamped calendar date")
}

fn days_in_month(year: i32, month: u32) -> u32 {
    let (next_year, next_month) = if month == 12 {
        (year + 1, 1)
    } else {
        (year, month + 1)
    };
    let first_next = NaiveDate::from_ymd_opt(next_year, next_month, 1).expect("valid month start");
    (first_next - Duration::days(1)).day()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn monthly_clamps_february() {
        let d = NaiveDate::from_ymd_opt(2026, 1, 31).unwrap();
        let next = next_occurrence_date(&RecurrenceRule::MonthlyDay { day: 31 }, Some(d), d);
        assert_eq!(next, NaiveDate::from_ymd_opt(2026, 2, 28).unwrap());
    }

    #[test]
    fn weekly_picks_next_matching_weekday() {
        // 2026-11-30 is Monday (1)
        let mon = NaiveDate::from_ymd_opt(2026, 11, 30).unwrap();
        let next = next_occurrence_date(
            &RecurrenceRule::Weekly {
                weekdays: vec![1, 3],
            },
            Some(mon),
            mon,
        );
        assert_eq!(next, NaiveDate::from_ymd_opt(2026, 12, 2).unwrap());
    }
}
