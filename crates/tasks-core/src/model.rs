use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Deserializer, Serialize};

pub fn deserialize_double_option<'de, T, D>(deserializer: D) -> Result<Option<Option<T>>, D::Error>
where
    T: Deserialize<'de>,
    D: Deserializer<'de>,
{
    Deserialize::deserialize(deserializer).map(Some)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Priority {
    P1,
    P2,
    P3,
    #[default]
    P4,
}

impl Priority {
    pub fn as_str(&self) -> &'static str {
        match self {
            Priority::P1 => "p1",
            Priority::P2 => "p2",
            Priority::P3 => "p3",
            Priority::P4 => "p4",
        }
    }

    pub fn from_db(s: &str) -> Self {
        match s {
            "p1" => Priority::P1,
            "p2" => Priority::P2,
            "p3" => Priority::P3,
            _ => Priority::P4,
        }
    }

    pub fn sort_rank(&self) -> i32 {
        match self {
            Priority::P1 => 1,
            Priority::P2 => 2,
            Priority::P3 => 3,
            Priority::P4 => 4,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum TaskStatus {
    #[default]
    Open,
    Completed,
    Canceled,
}

impl TaskStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            TaskStatus::Open => "open",
            TaskStatus::Completed => "completed",
            TaskStatus::Canceled => "canceled",
        }
    }

    pub fn from_db(s: &str) -> Self {
        match s {
            "completed" => TaskStatus::Completed,
            "canceled" => TaskStatus::Canceled,
            _ => TaskStatus::Open,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum ProjectStatus {
    #[default]
    Active,
    Completed,
    Canceled,
}

impl ProjectStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            ProjectStatus::Active => "active",
            ProjectStatus::Completed => "completed",
            ProjectStatus::Canceled => "canceled",
        }
    }

    pub fn from_db(s: &str) -> Self {
        match s {
            "completed" => ProjectStatus::Completed,
            "canceled" => ProjectStatus::Canceled,
            _ => ProjectStatus::Active,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum ScheduleState {
    #[default]
    Inbox,
    Anytime,
    Someday,
    Scheduled,
}

impl ScheduleState {
    pub fn as_str(&self) -> &'static str {
        match self {
            ScheduleState::Inbox => "inbox",
            ScheduleState::Anytime => "anytime",
            ScheduleState::Someday => "someday",
            ScheduleState::Scheduled => "scheduled",
        }
    }

    pub fn from_db(s: &str) -> Self {
        match s {
            "anytime" => ScheduleState::Anytime,
            "someday" => ScheduleState::Someday,
            "scheduled" => ScheduleState::Scheduled,
            _ => ScheduleState::Inbox,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimeBlock {
    pub start_minute: u16,
    pub duration_minutes: u16,
}

impl TimeBlock {
    pub fn validate(&self) -> Result<(), String> {
        if self.start_minute >= 24 * 60 {
            return Err("start_minute deve estar entre 0 e 1439".into());
        }
        if self.duration_minutes == 0 || self.duration_minutes > 24 * 60 {
            return Err("duration_minutes deve estar entre 1 e 1440".into());
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RecurrenceRule {
    Daily,
    /// ISO weekdays: 1 = Monday .. 7 = Sunday
    Weekly { weekdays: Vec<u8> },
    MonthlyDay { day: u8 },
    IntervalDays { days: u16 },
    AfterCompletionDays { days: u16 },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Area {
    pub id: String,
    pub name: String,
    pub position: i64,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub deleted_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProjectScheduleState {
    #[default]
    Anytime,
    Someday,
}

impl ProjectScheduleState {
    pub fn as_str(&self) -> &'static str {
        match self {
            ProjectScheduleState::Anytime => "anytime",
            ProjectScheduleState::Someday => "someday",
        }
    }

    pub fn from_db(s: &str) -> Self {
        match s {
            "someday" => ProjectScheduleState::Someday,
            _ => ProjectScheduleState::Anytime,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Project {
    pub id: String,
    pub name: String,
    pub notes: String,
    pub area_id: Option<String>,
    pub parent_project_id: Option<String>,
    pub deadline: Option<NaiveDate>,
    pub status: ProjectStatus,
    pub schedule_state: ProjectScheduleState,
    pub tags: Vec<Tag>,
    pub position: i64,
    pub progress_done: usize,
    pub progress_total: usize,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub completed_at: Option<DateTime<Utc>>,
    pub deleted_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Section {
    pub id: String,
    pub project_id: String,
    pub name: String,
    pub position: i64,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub deleted_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tag {
    pub id: String,
    pub name: String,
    pub color: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChecklistItem {
    pub id: String,
    pub task_id: String,
    pub title: String,
    pub completed: bool,
    pub position: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Task {
    pub id: String,
    pub title: String,
    pub notes: String,
    pub status: TaskStatus,
    pub priority: Priority,
    pub schedule_state: ScheduleState,
    pub planned_date: Option<NaiveDate>,
    pub time_block: Option<TimeBlock>,
    pub deadline: Option<NaiveDate>,
    pub recurrence: Option<RecurrenceRule>,
    pub area_id: Option<String>,
    pub project_id: Option<String>,
    pub section_id: Option<String>,
    pub position: i64,
    pub tags: Vec<Tag>,
    pub checklist: Vec<ChecklistItem>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub completed_at: Option<DateTime<Utc>>,
    pub deleted_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TodayView {
    pub date: NaiveDate,
    pub overdue_tasks: Vec<Task>,
    pub today_tasks: Vec<Task>,
    pub deadline_alerts: Vec<Task>,
    pub habits_today: Vec<HabitWithStats>,
    pub pinned_countdowns: Vec<CountdownView>,
    pub active_focus: Option<FocusSessionView>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EisenhowerMatrix {
    pub q1_do_first: Vec<Task>,
    pub q2_schedule: Vec<Task>,
    pub q3_delegate: Vec<Task>,
    pub q4_eliminate: Vec<Task>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StructureSummary {
    pub areas: Vec<Area>,
    pub projects: Vec<Project>,
    pub sections: Vec<Section>,
    pub tags: Vec<Tag>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SidebarCounts {
    pub inbox: usize,
    pub today: usize,
    pub upcoming: usize,
    pub anytime: usize,
    pub someday: usize,
    pub eisenhower_open: usize,
    pub habits_due_today: usize,
    pub countdowns: usize,
    pub active_focus: bool,
    pub trash: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrashBundle {
    pub tasks: Vec<Task>,
    pub projects: Vec<Project>,
    pub areas: Vec<Area>,
    pub sections: Vec<Section>,
    pub checklist_items: Vec<ChecklistItem>,
    pub habits: Vec<Habit>,
    pub habit_checkins: Vec<HabitCheckin>,
    pub countdowns: Vec<Countdown>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CreateTaskInput {
    pub title: String,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub priority: Priority,
    pub schedule_state: Option<ScheduleState>,
    pub planned_date: Option<NaiveDate>,
    pub time_block: Option<TimeBlock>,
    pub deadline: Option<NaiveDate>,
    pub recurrence: Option<RecurrenceRule>,
    pub area_id: Option<String>,
    pub project_id: Option<String>,
    pub section_id: Option<String>,
    #[serde(default)]
    pub tag_names: Vec<String>,
    #[serde(default)]
    pub checklist_titles: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct UpdateTaskInput {
    pub title: Option<String>,
    pub notes: Option<String>,
    pub priority: Option<Priority>,
    pub schedule_state: Option<ScheduleState>,
    #[serde(default, deserialize_with = "deserialize_double_option")]
    pub planned_date: Option<Option<NaiveDate>>,
    #[serde(default, deserialize_with = "deserialize_double_option")]
    pub time_block: Option<Option<TimeBlock>>,
    #[serde(default, deserialize_with = "deserialize_double_option")]
    pub deadline: Option<Option<NaiveDate>>,
    #[serde(default, deserialize_with = "deserialize_double_option")]
    pub recurrence: Option<Option<RecurrenceRule>>,
    #[serde(default, deserialize_with = "deserialize_double_option")]
    pub area_id: Option<Option<String>>,
    #[serde(default, deserialize_with = "deserialize_double_option")]
    pub project_id: Option<Option<String>>,
    #[serde(default, deserialize_with = "deserialize_double_option")]
    pub section_id: Option<Option<String>>,
    pub tag_names: Option<Vec<String>>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CreateProjectInput {
    pub name: String,
    #[serde(default)]
    pub notes: String,
    pub area_id: Option<String>,
    pub parent_project_id: Option<String>,
    pub deadline: Option<NaiveDate>,
    pub schedule_state: Option<ProjectScheduleState>,
    #[serde(default)]
    pub tag_names: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct UpdateProjectInput {
    pub name: Option<String>,
    pub notes: Option<String>,
    #[serde(default, deserialize_with = "deserialize_double_option")]
    pub area_id: Option<Option<String>>,
    #[serde(default, deserialize_with = "deserialize_double_option")]
    pub parent_project_id: Option<Option<String>>,
    #[serde(default, deserialize_with = "deserialize_double_option")]
    pub deadline: Option<Option<NaiveDate>>,
    pub schedule_state: Option<ProjectScheduleState>,
    pub tag_names: Option<Vec<String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompleteTaskResult {
    pub completed_task: Task,
    pub next_occurrence: Option<Task>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectCompletion {
    pub project: Project,
    pub completed_project_ids: Vec<String>,
    pub completed_task_ids: Vec<String>,
}

// -----------------------------------------------------------------------------
// Phase 2: Habits, Focus Sessions (Pomodoro/Stopwatch), and Countdowns
// -----------------------------------------------------------------------------

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum HabitFrequency {
    #[default]
    Daily,
    /// ISO weekdays: 1 = Monday .. 7 = Sunday
    Weekdays { weekdays: Vec<u8> },
    TimesPerWeek { target: u8 },
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum HabitGoal {
    #[default]
    Binary,
    Quantitative { target: f64, unit: String },
}

impl HabitGoal {
    pub fn is_time_minutes(&self) -> bool {
        match self {
            HabitGoal::Quantitative { unit, .. } => matches!(
                unit.trim().to_ascii_lowercase().as_str(),
                "min" | "mins" | "minuto" | "minutos"
            ),
            HabitGoal::Binary => false,
        }
    }

    pub fn is_time_hours(&self) -> bool {
        match self {
            HabitGoal::Quantitative { unit, .. } => matches!(
                unit.trim().to_ascii_lowercase().as_str(),
                "h" | "hr" | "hrs" | "hora" | "horas"
            ),
            HabitGoal::Binary => false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CheckinStatus {
    Done,
    Partial,
    Skipped,
}

impl CheckinStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            CheckinStatus::Done => "done",
            CheckinStatus::Partial => "partial",
            CheckinStatus::Skipped => "skipped",
        }
    }

    pub fn from_db(s: &str) -> Self {
        match s {
            "done" => CheckinStatus::Done,
            "skipped" => CheckinStatus::Skipped,
            _ => CheckinStatus::Partial,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Habit {
    pub id: String,
    pub name: String,
    pub notes: String,
    pub area_id: Option<String>,
    pub frequency: HabitFrequency,
    pub goal: HabitGoal,
    pub archived: bool,
    pub position: i64,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub deleted_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HabitCheckin {
    pub id: String,
    pub habit_id: String,
    pub date: NaiveDate,
    pub status: CheckinStatus,
    pub value: f64,
    pub notes: String,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HabitDayState {
    pub date: NaiveDate,
    pub scheduled: bool,
    pub status: Option<CheckinStatus>,
    pub value: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HabitWithStats {
    pub habit: Habit,
    pub due_today: bool,
    pub today_checkin: Option<HabitCheckin>,
    pub current_streak: usize,
    pub best_streak: usize,
    pub completion_rate_30d: f64,
    pub week_done: usize,
    pub week_target: usize,
    pub recent_days: Vec<HabitDayState>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CreateHabitInput {
    pub name: String,
    #[serde(default)]
    pub notes: String,
    pub area_id: Option<String>,
    #[serde(default)]
    pub frequency: HabitFrequency,
    #[serde(default)]
    pub goal: HabitGoal,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct UpdateHabitInput {
    pub name: Option<String>,
    pub notes: Option<String>,
    #[serde(default, deserialize_with = "deserialize_double_option")]
    pub area_id: Option<Option<String>>,
    pub frequency: Option<HabitFrequency>,
    pub goal: Option<HabitGoal>,
    pub archived: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CheckinHabitInput {
    pub habit_id: String,
    pub date: Option<NaiveDate>,
    pub status: Option<CheckinStatus>,
    pub value: Option<f64>,
    pub delta: Option<f64>,
    pub notes: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum FocusMode {
    #[default]
    Pomodoro,
    Stopwatch,
}

impl FocusMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            FocusMode::Pomodoro => "pomodoro",
            FocusMode::Stopwatch => "stopwatch",
        }
    }

    pub fn from_db(s: &str) -> Self {
        match s {
            "stopwatch" => FocusMode::Stopwatch,
            _ => FocusMode::Pomodoro,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum FocusStatus {
    #[default]
    Running,
    Completed,
    Interrupted,
}

impl FocusStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            FocusStatus::Running => "running",
            FocusStatus::Completed => "completed",
            FocusStatus::Interrupted => "interrupted",
        }
    }

    pub fn from_db(s: &str) -> Self {
        match s {
            "completed" => FocusStatus::Completed,
            "interrupted" => FocusStatus::Interrupted,
            _ => FocusStatus::Running,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FocusSession {
    pub id: String,
    pub mode: FocusMode,
    pub status: FocusStatus,
    pub planned_seconds: Option<u32>,
    pub elapsed_seconds: u32,
    pub started_at: DateTime<Utc>,
    pub ended_at: Option<DateTime<Utc>>,
    pub paused_at: Option<DateTime<Utc>>,
    pub paused_seconds: u32,
    pub task_id: Option<String>,
    pub habit_id: Option<String>,
    pub notes: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FocusSessionView {
    pub session: FocusSession,
    pub target_label: Option<String>,
    pub target_kind: Option<String>,
    pub project_name: Option<String>,
    pub area_name: Option<String>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct FocusSettings {
    pub work_minutes: u16,
    pub short_break_minutes: u16,
    pub long_break_minutes: u16,
    pub cycles_before_long_break: u8,
}

impl Default for FocusSettings {
    fn default() -> Self {
        Self {
            work_minutes: 25,
            short_break_minutes: 5,
            long_break_minutes: 15,
            cycles_before_long_break: 4,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FocusBreakdownItem {
    pub id: Option<String>,
    pub name: String,
    pub seconds: u64,
    pub sessions: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FocusOverview {
    pub active_session: Option<FocusSessionView>,
    pub settings: FocusSettings,
    pub today_seconds: u64,
    pub today_completed_sessions: usize,
    pub week_seconds: u64,
    pub by_area: Vec<FocusBreakdownItem>,
    pub by_project: Vec<FocusBreakdownItem>,
    pub recent_sessions: Vec<FocusSessionView>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct StartFocusInput {
    #[serde(default)]
    pub mode: FocusMode,
    pub planned_minutes: Option<u16>,
    pub task_id: Option<String>,
    pub habit_id: Option<String>,
    #[serde(default)]
    pub notes: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FinishFocusInput {
    pub id: String,
    pub elapsed_seconds: u32,
    pub completed: bool,
    pub notes: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FinishFocusResult {
    pub session: FocusSessionView,
    pub habit_checkin_updated: Option<HabitCheckin>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LogFocusInput {
    #[serde(default)]
    pub mode: FocusMode,
    pub duration_minutes: u16,
    pub task_id: Option<String>,
    pub habit_id: Option<String>,
    #[serde(default)]
    pub notes: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum CountdownDirection {
    #[default]
    Down,
    Up,
}

impl CountdownDirection {
    pub fn as_str(&self) -> &'static str {
        match self {
            CountdownDirection::Down => "down",
            CountdownDirection::Up => "up",
        }
    }

    pub fn from_db(s: &str) -> Self {
        match s {
            "up" => CountdownDirection::Up,
            _ => CountdownDirection::Down,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Countdown {
    pub id: String,
    pub title: String,
    pub notes: String,
    pub target_date: NaiveDate,
    pub direction: CountdownDirection,
    pub repeat_yearly: bool,
    pub pinned: bool,
    pub project_id: Option<String>,
    pub task_id: Option<String>,
    pub position: i64,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub deleted_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CountdownView {
    pub countdown: Countdown,
    /// Mirrors linked Project/Task deadline or rolls yearly when `repeat_yearly` is true.
    pub effective_date: NaiveDate,
    /// Positive = days remaining (Down) or days elapsed (Up). Negative = overdue (Down) or future (Up).
    pub days_delta: i64,
    pub linked_kind: Option<String>,
    pub linked_name: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateCountdownInput {
    pub title: String,
    #[serde(default)]
    pub notes: String,
    pub target_date: Option<NaiveDate>,
    #[serde(default)]
    pub direction: CountdownDirection,
    #[serde(default)]
    pub repeat_yearly: bool,
    #[serde(default)]
    pub pinned: bool,
    pub project_id: Option<String>,
    pub task_id: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct UpdateCountdownInput {
    pub title: Option<String>,
    pub notes: Option<String>,
    pub target_date: Option<NaiveDate>,
    pub direction: Option<CountdownDirection>,
    pub repeat_yearly: Option<bool>,
    pub pinned: Option<bool>,
    #[serde(default, deserialize_with = "deserialize_double_option")]
    pub project_id: Option<Option<String>>,
    #[serde(default, deserialize_with = "deserialize_double_option")]
    pub task_id: Option<Option<String>>,
}
