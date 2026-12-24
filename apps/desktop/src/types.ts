export type Priority = "p1" | "p2" | "p3" | "p4";
export type TaskStatus = "open" | "completed" | "canceled";
export type ProjectStatus = "active" | "completed" | "canceled";
export type ScheduleState = "inbox" | "anytime" | "someday" | "scheduled";

export interface TimeBlock {
  start_minute: number;
  duration_minutes: number;
}

export type RecurrenceRule =
  | { kind: "daily" }
  | { kind: "weekly"; weekdays: number[] }
  | { kind: "monthly_day"; day: number }
  | { kind: "interval_days"; days: number }
  | { kind: "after_completion_days"; days: number };

export interface Area {
  id: string;
  name: string;
  position: number;
  created_at: string;
  updated_at: string;
  deleted_at: string | null;
}

export type ProjectScheduleState = "anytime" | "someday";

export interface Project {
  id: string;
  name: string;
  notes: string;
  area_id: string | null;
  parent_project_id: string | null;
  deadline: string | null;
  status: ProjectStatus;
  schedule_state: ProjectScheduleState;
  tags: Tag[];
  position: number;
  progress_done: number;
  progress_total: number;
  created_at: string;
  updated_at: string;
  completed_at: string | null;
  deleted_at: string | null;
}

export interface ProjectCompletion {
  project: Project;
  completed_project_ids: string[];
  completed_task_ids: string[];
}

export interface Section {
  id: string;
  project_id: string;
  name: string;
  position: number;
  created_at: string;
  updated_at: string;
  deleted_at: string | null;
}

export interface Tag {
  id: string;
  name: string;
  color: string | null;
}

export interface ChecklistItem {
  id: string;
  task_id: string;
  title: string;
  completed: boolean;
  position: number;
}

export interface Task {
  id: string;
  title: string;
  notes: string;
  status: TaskStatus;
  priority: Priority;
  schedule_state: ScheduleState;
  planned_date: string | null;
  time_block: TimeBlock | null;
  deadline: string | null;
  recurrence: RecurrenceRule | null;
  area_id: string | null;
  project_id: string | null;
  section_id: string | null;
  position: number;
  tags: Tag[];
  checklist: ChecklistItem[];
  created_at: string;
  updated_at: string;
  completed_at: string | null;
  deleted_at: string | null;
}

export interface TodayView {
  date: string;
  overdue_tasks: Task[];
  today_tasks: Task[];
  deadline_alerts: Task[];
  habits_today: HabitWithStats[];
  pinned_countdowns: CountdownView[];
  active_focus: FocusSessionView | null;
}

export interface EisenhowerMatrix {
  q1_do_first: Task[];
  q2_schedule: Task[];
  q3_delegate: Task[];
  q4_eliminate: Task[];
}

export interface StructureSummary {
  areas: Area[];
  projects: Project[];
  sections: Section[];
  tags: Tag[];
}

export interface SidebarCounts {
  inbox: number;
  today: number;
  upcoming: number;
  anytime: number;
  someday: number;
  eisenhower_open: number;
  habits_due_today: number;
  countdowns: number;
  active_focus: boolean;
  trash: number;
}

export interface TrashBundle {
  tasks: Task[];
  projects: Project[];
  areas: Area[];
  sections: Section[];
  checklist_items: ChecklistItem[];
  habits: Habit[];
  habit_checkins: HabitCheckin[];
  countdowns: Countdown[];
}

export interface BootstrapPayload {
  today: TodayView;
  structure: StructureSummary;
  counts: SidebarCounts;
  db_path: string;
}

export type TokenKind =
  | "planned_date"
  | "time_block"
  | "deadline"
  | "recurrence"
  | "priority"
  | "project"
  | "section"
  | "tag";

export interface TokenSpan {
  start: number;
  end: number;
  utf16_start: number;
  utf16_end: number;
  kind: TokenKind;
  raw: string;
  label: string;
}

export interface ParsedInput {
  raw: string;
  clean_title: string;
  planned_date: string | null;
  time_block: TimeBlock | null;
  deadline: string | null;
  recurrence: RecurrenceRule | null;
  priority: Priority | null;
  project_path: string[] | null;
  section_name: string | null;
  tags: string[];
  spans: TokenSpan[];
}

export interface UpdateTaskInput {
  title?: string;
  notes?: string;
  priority?: Priority;
  schedule_state?: ScheduleState;
  planned_date?: string | null;
  time_block?: TimeBlock | null;
  deadline?: string | null;
  recurrence?: RecurrenceRule | null;
  area_id?: string | null;
  project_id?: string | null;
  section_id?: string | null;
  tag_names?: string[];
}

export type ActiveView =
  | { kind: "today" }
  | { kind: "inbox" }
  | { kind: "upcoming" }
  | { kind: "anytime" }
  | { kind: "someday" }
  | { kind: "eisenhower" }
  | { kind: "habits" }
  | { kind: "focus" }
  | { kind: "countdowns" }
  | { kind: "logbook" }
  | { kind: "trash" }
  | { kind: "area"; id: string }
  | { kind: "project"; id: string }
  | { kind: "tag"; name: string }
  | { kind: "search"; query: string };

// Phase 2 types
export type HabitFrequency =
  | { kind: "daily" }
  | { kind: "weekdays"; weekdays: number[] }
  | { kind: "times_per_week"; target: number };

export type HabitGoal =
  | { kind: "binary" }
  | { kind: "quantitative"; target: number; unit: string };

export type CheckinStatus = "done" | "partial" | "skipped";

export interface Habit {
  id: string;
  name: string;
  notes: string;
  area_id: string | null;
  frequency: HabitFrequency;
  goal: HabitGoal;
  archived: boolean;
  position: number;
  created_at: string;
  updated_at: string;
  deleted_at: string | null;
}

export interface HabitCheckin {
  id: string;
  habit_id: string;
  date: string;
  status: CheckinStatus;
  value: number;
  notes: string;
  updated_at: string;
}

export interface HabitDayState {
  date: string;
  scheduled: boolean;
  status: CheckinStatus | null;
  value: number;
}

export interface HabitWithStats {
  habit: Habit;
  due_today: boolean;
  today_checkin: HabitCheckin | null;
  current_streak: number;
  best_streak: number;
  completion_rate_30d: number;
  week_done: number;
  week_target: number;
  recent_days: HabitDayState[];
}

export type FocusMode = "pomodoro" | "stopwatch";
export type FocusStatus = "running" | "completed" | "interrupted";

export interface FocusSession {
  id: string;
  mode: FocusMode;
  status: FocusStatus;
  planned_seconds: number | null;
  elapsed_seconds: number;
  started_at: string;
  ended_at: string | null;
  paused_at: string | null;
  paused_seconds: number;
  task_id: string | null;
  habit_id: string | null;
  notes: string;
}

export interface FocusSessionView {
  session: FocusSession;
  target_label: string | null;
  target_kind: string | null;
  project_name: string | null;
  area_name: string | null;
}

export interface FocusSettings {
  work_minutes: number;
  short_break_minutes: number;
  long_break_minutes: number;
  cycles_before_long_break: number;
}

export interface FocusBreakdownItem {
  id: string | null;
  name: string;
  seconds: number;
  sessions: number;
}

export interface FocusOverview {
  active_session: FocusSessionView | null;
  settings: FocusSettings;
  today_seconds: number;
  today_completed_sessions: number;
  week_seconds: number;
  by_area: FocusBreakdownItem[];
  by_project: FocusBreakdownItem[];
  recent_sessions: FocusSessionView[];
}

export interface FinishFocusResult {
  session: FocusSessionView;
  habit_checkin_updated: HabitCheckin | null;
}

export type CountdownDirection = "down" | "up";

export interface Countdown {
  id: string;
  title: string;
  notes: string;
  target_date: string;
  direction: CountdownDirection;
  repeat_yearly: boolean;
  pinned: boolean;
  project_id: string | null;
  task_id: string | null;
  position: number;
  created_at: string;
  updated_at: string;
  deleted_at: string | null;
}

export interface CountdownView {
  countdown: Countdown;
  effective_date: string;
  days_delta: number;
  linked_kind: string | null;
  linked_name: string | null;
}
