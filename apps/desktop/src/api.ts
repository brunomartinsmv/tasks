import { invoke as tauriInvoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type {
  Area,
  CheckinStatus,
  ChecklistItem,
  CountdownDirection,
  CountdownView,
  EisenhowerMatrix,
  FinishFocusResult,
  FocusMode,
  FocusOverview,
  FocusSessionView,
  FocusSettings,
  Habit,
  HabitCheckin,
  HabitFrequency,
  HabitGoal,
  HabitWithStats,
  ParsedInput,
  Priority,
  Project,
  ProjectCompletion,
  ScheduleState,
  Section,
  SidebarCounts,
  StructureSummary,
  Task,
  TodayView,
  TrashBundle,
  UpdateTaskInput,
} from "./types";

function isTauriRuntime(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

function getPreviewToken(): string {
  if (typeof window === "undefined" || typeof document === "undefined") return "";
  // Support `#token=...` for authenticated Tailscale/LAN preview sessions (stripped from URL immediately)
  const hash = window.location.hash;
  if (hash.startsWith("#token=")) {
    const tok = decodeURIComponent(hash.slice("#token=".length));
    if (tok) {
      sessionStorage.setItem("tasks-preview-token", tok);
      window.history.replaceState(null, "", window.location.pathname + window.location.search);
      return tok;
    }
  }
  const stored = sessionStorage.getItem("tasks-preview-token");
  if (stored) return stored;
  return (
    document
      .querySelector('meta[name="tasks-preview-token"]')
      ?.getAttribute("content") ?? ""
  );
}

async function call<T>(cmd: string, args: Record<string, unknown> = {}): Promise<T> {
  if (isTauriRuntime()) {
    return tauriInvoke<T>(cmd, args);
  }
  const headers: Record<string, string> = {
    "Content-Type": "application/json",
  };
  const token = getPreviewToken();
  if (token) headers["X-Tasks-Token"] = token;

  const resp = await fetch(`/api/${cmd}`, {
    method: "POST",
    headers,
    body: JSON.stringify(args),
  });
  const text = await resp.text();
  let data: unknown = null;
  if (text) {
    try {
      data = JSON.parse(text);
    } catch {
      if (resp.ok) {
        throw new Error(`Resposta JSON inválida em /api/${cmd} (HTTP ${resp.status})`);
      }
    }
  }
  if (!resp.ok) {
    const errMsg =
      data && typeof data === "object" && "error" in data && typeof data.error === "string"
        ? data.error
        : `HTTP ${resp.status}`;
    throw new Error(errMsg);
  }
  return data as T;
}

export const api = {
  getToday: () => call<TodayView>("get_today"),
  getStructure: () => call<StructureSummary>("get_structure"),
  getSidebarCounts: () => call<SidebarCounts>("get_sidebar_counts"),
  listTasksByView: (view: string, id?: string, includeCompleted?: boolean) =>
    call<Task[]>("list_tasks_by_view", {
      view,
      id: id ?? null,
      includeCompleted: includeCompleted ?? false,
    }),
  listOpenTasks: () =>
    call<Task[]>("list_tasks_by_view", {
      view: "open",
      id: null,
      includeCompleted: false,
    }),
  getEisenhower: () => call<EisenhowerMatrix>("get_eisenhower"),
  listTrash: () => call<TrashBundle>("list_trash"),

  parseQuickInput: (text: string, ignoredRaws: string[]) =>
    call<ParsedInput>("parse_quick_input", { text, ignoredRaws }),

  quickAddTask: (params: {
    text: string;
    ignoredRaws: string[];
    createMissingProjects?: boolean;
    defaultScheduleState?: ScheduleState | null;
    defaultPlannedDate?: string | null;
    defaultProjectId?: string | null;
    defaultAreaId?: string | null;
    defaultSectionId?: string | null;
    defaultPriority?: Priority | null;
  }) =>
    call<Task>("quick_add_task", {
      text: params.text,
      ignoredRaws: params.ignoredRaws,
      createMissingProjects: params.createMissingProjects ?? false,
      defaultScheduleState: params.defaultScheduleState ?? null,
      defaultPlannedDate: params.defaultPlannedDate ?? null,
      defaultProjectId: params.defaultProjectId ?? null,
      defaultAreaId: params.defaultAreaId ?? null,
      defaultSectionId: params.defaultSectionId ?? null,
      defaultPriority: params.defaultPriority ?? null,
    }),

  updateTask: (id: string, input: UpdateTaskInput) =>
    call<Task>("update_task", { id, input }),
  completeTask: (id: string) =>
    call<{ completed_task: Task; next_occurrence: Task | null }>("complete_task", { id }),
  reopenTask: (id: string) => call<Task>("reopen_task", { id }),
  softDeleteTask: (id: string) => call<void>("soft_delete_task", { id }),
  restoreTask: (id: string) => call<Task>("restore_task", { id }),
  purgeTask: (id: string) => call<void>("purge_task", { id }),
  emptyTrash: () => call<void>("empty_trash"),

  addChecklistItem: (taskId: string, title: string) =>
    call<ChecklistItem>("add_checklist_item", { taskId, title }),
  toggleChecklistItem: (itemId: string) =>
    call<ChecklistItem>("toggle_checklist_item", { itemId }),
  deleteChecklistItem: (itemId: string) =>
    call<void>("delete_checklist_item", { itemId }),
  restoreChecklistItem: (itemId: string) =>
    call<ChecklistItem>("restore_checklist_item", { itemId }),
  purgeChecklistItem: (itemId: string) =>
    call<void>("purge_checklist_item", { itemId }),

  createArea: (name: string) => call<Area>("create_area", { name }),
  renameArea: (id: string, name: string) => call<Area>("rename_area", { id, name }),
  softDeleteArea: (id: string) => call<void>("soft_delete_area", { id }),
  restoreArea: (id: string) => call<Area>("restore_area", { id }),
  purgeArea: (id: string) => call<void>("purge_area", { id }),

  createProject: (input: {
    name: string;
    notes?: string;
    area_id?: string | null;
    parent_project_id?: string | null;
    deadline?: string | null;
    schedule_state?: "anytime" | "someday";
    tag_names?: string[];
  }) => call<Project>("create_project", { input }),
  updateProject: (
    id: string,
    input: {
      name?: string;
      notes?: string;
      area_id?: string | null;
      parent_project_id?: string | null;
      deadline?: string | null;
      schedule_state?: "anytime" | "someday";
      tag_names?: string[];
    },
  ) => call<Project>("update_project", { id, input }),
  completeProject: (id: string, completeChildren: boolean) =>
    call<ProjectCompletion>("complete_project", { id, completeChildren }),
  undoProjectCompletion: (id: string, projectIds: string[], taskIds: string[]) =>
    call<Project>("undo_project_completion", { id, projectIds, taskIds }),
  reopenProject: (id: string) => call<Project>("reopen_project", { id }),
  listCompletedProjects: () => call<Project[]>("list_completed_projects"),
  softDeleteProject: (id: string) => call<void>("soft_delete_project", { id }),
  restoreProject: (id: string) => call<Project>("restore_project", { id }),
  purgeProject: (id: string) => call<void>("purge_project", { id }),

  createSection: (projectId: string, name: string) =>
    call<Section>("create_section", { projectId, name }),
  renameSection: (id: string, name: string) => call<Section>("rename_section", { id, name }),
  softDeleteSection: (id: string) => call<void>("soft_delete_section", { id }),
  restoreSection: (id: string) => call<Section>("restore_section", { id }),
  purgeSection: (id: string) => call<void>("purge_section", { id }),

  // Phase 2: Habits
  listHabits: (includeArchived = false) =>
    call<HabitWithStats[]>("list_habits", { includeArchived }),
  createHabit: (input: {
    name: string;
    notes?: string;
    area_id?: string | null;
    frequency?: HabitFrequency;
    goal?: HabitGoal;
  }) => call<Habit>("create_habit", { input }),
  updateHabit: (
    id: string,
    input: {
      name?: string;
      notes?: string;
      area_id?: string | null;
      frequency?: HabitFrequency;
      goal?: HabitGoal;
      archived?: boolean;
    },
  ) => call<Habit>("update_habit", { id, input }),
  checkinHabit: (input: {
    habit_id: string;
    date?: string | null;
    status?: CheckinStatus | null;
    value?: number | null;
    delta?: number | null;
    notes?: string | null;
  }) => call<HabitCheckin>("checkin_habit", { input }),
  clearHabitCheckin: (habitId: string, date?: string | null) =>
    call<void>("clear_habit_checkin", { habitId, date: date ?? null }),
  softDeleteHabit: (id: string) => call<void>("soft_delete_habit", { id }),
  restoreHabit: (id: string) => call<Habit>("restore_habit", { id }),
  purgeHabit: (id: string) => call<void>("purge_habit", { id }),
  restoreHabitCheckin: (id: string) => call<HabitCheckin>("restore_habit_checkin", { id }),
  purgeHabitCheckin: (id: string) => call<void>("purge_habit_checkin", { id }),

  // Phase 2: Focus
  getFocusOverview: () => call<FocusOverview>("get_focus_overview"),
  updateFocusSettings: (settings: FocusSettings) =>
    call<FocusSettings>("update_focus_settings", { settings }),
  startFocusSession: (input: {
    mode: FocusMode;
    planned_minutes?: number | null;
    task_id?: string | null;
    habit_id?: string | null;
    notes?: string;
  }) => call<FocusSessionView>("start_focus_session", { input }),
  pauseFocusSession: (id: string) => call<FocusSessionView>("pause_focus_session", { id }),
  resumeFocusSession: (id: string) => call<FocusSessionView>("resume_focus_session", { id }),
  finishFocusSession: (input: {
    id: string;
    elapsed_seconds: number;
    completed: boolean;
    notes?: string | null;
  }) => call<FinishFocusResult>("finish_focus_session", { input }),

  // Phase 2: Countdowns
  listCountdowns: () => call<CountdownView[]>("list_countdowns"),
  createCountdown: (input: {
    title: string;
    notes?: string;
    target_date?: string | null;
    direction?: CountdownDirection;
    repeat_yearly?: boolean;
    pinned?: boolean;
    project_id?: string | null;
    task_id?: string | null;
  }) => call<CountdownView>("create_countdown", { input }),
  updateCountdown: (
    id: string,
    input: {
      title?: string;
      notes?: string;
      target_date?: string;
      direction?: CountdownDirection;
      repeat_yearly?: boolean;
      pinned?: boolean;
      project_id?: string | null;
      task_id?: string | null;
    },
  ) => call<CountdownView>("update_countdown", { id, input }),
  softDeleteCountdown: (id: string) => call<void>("soft_delete_countdown", { id }),
  restoreCountdown: (id: string) => call<CountdownView>("restore_countdown", { id }),
  purgeCountdown: (id: string) => call<void>("purge_countdown", { id }),

  onExternalDbChange: (cb: () => void): Promise<UnlistenFn> => {
    if (isTauriRuntime()) {
      return listen("tasks://db-changed", () => cb());
    }
    let lastKey = "";
    const timer = window.setInterval(async () => {
      try {
        const token = getPreviewToken();
        const res = await fetch("/api/revision", {
          headers: token ? { "X-Tasks-Token": token } : undefined,
        });
        if (!res.ok) return;
        const { data_version, revision } = await res.json();
        const key = `${data_version}:${revision}`;
        if (lastKey && key !== lastKey) {
          cb();
        }
        lastKey = key;
      } catch {
        // ignore transient poll errors
      }
    }, 1200);
    return Promise.resolve(() => window.clearInterval(timer));
  },
};

export function formatMinutes(mins: number): string {
  const h = Math.floor(mins / 60) % 24;
  const m = mins % 60;
  return `${String(h).padStart(2, "0")}:${String(m).padStart(2, "0")}`;
}

export function formatTimeBlock(start: number, duration: number): string {
  return `${formatMinutes(start)}–${formatMinutes(start + duration)}`;
}

export function formatShortDate(iso: string, todayIso: string): string {
  if (iso === todayIso) return "Hoje";
  const [ty, tm, td] = todayIso.split("-").map(Number);
  const [y, m, d] = iso.split("-").map(Number);
  const tDate = Date.UTC(ty, tm - 1, td);
  const target = Date.UTC(y, m - 1, d);
  const diff = Math.round((target - tDate) / 86_400_000);
  if (diff === 1) return "Amanhã";
  if (diff === -1) return "Ontem";
  const dayMonth = `${String(d).padStart(2, "0")}/${String(m).padStart(2, "0")}`;
  return y === ty ? dayMonth : `${dayMonth}/${y}`;
}

export function localTodayIso(): string {
  const d = new Date();
  const y = d.getFullYear();
  const m = String(d.getMonth() + 1).padStart(2, "0");
  const day = String(d.getDate()).padStart(2, "0");
  return `${y}-${m}-${day}`;
}

export function formatTimerClock(totalSeconds: number): string {
  const clamped = Math.max(0, Math.floor(totalSeconds));
  const h = Math.floor(clamped / 3600);
  const m = Math.floor((clamped % 3600) / 60);
  const s = clamped % 60;
  if (h > 0) {
    return `${h}:${String(m).padStart(2, "0")}:${String(s).padStart(2, "0")}`;
  }
  return `${String(m).padStart(2, "0")}:${String(s).padStart(2, "0")}`;
}

export function formatDurationHuman(totalSeconds: number): string {
  const mins = Math.round(totalSeconds / 60);
  if (mins < 60) return `${mins} min`;
  const h = Math.floor(mins / 60);
  const rem = mins % 60;
  return rem === 0 ? `${h}h` : `${h}h ${rem}m`;
}
