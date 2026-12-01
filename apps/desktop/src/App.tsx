import { useCallback, useEffect, useRef, useState } from "react";
import { api, formatShortDate, localTodayIso } from "./api";
import { CountdownsView } from "./components/CountdownsView";
import { EisenhowerView } from "./components/EisenhowerView";
import { FocusMiniBar } from "./components/FocusMiniBar";
import { FocusView } from "./components/FocusView";
import { HabitsView } from "./components/HabitsView";
import { CheckIcon, FlagIcon, HourglassIcon, PlusIcon, ProgressRing } from "./components/Icons";
import { QuickAdd } from "./components/QuickAdd";
import { Sidebar } from "./components/Sidebar";
import { TaskRow } from "./components/TaskRow";
import type {
  ActiveView,
  CountdownView,
  EisenhowerMatrix,
  FocusMode,
  FocusOverview,
  FocusSessionView,
  HabitWithStats,
  SidebarCounts,
  StructureSummary,
  Task,
  TodayView,
  TrashBundle,
} from "./types";

const emptyCounts: SidebarCounts = {
  inbox: 0,
  today: 0,
  upcoming: 0,
  anytime: 0,
  someday: 0,
  eisenhower_open: 0,
  habits_due_today: 0,
  countdowns: 0,
  active_focus: false,
  trash: 0,
};

const emptyStructure: StructureSummary = {
  areas: [],
  projects: [],
  sections: [],
  tags: [],
};

function computeWallElapsed(sessionView: FocusSessionView): number {
  const { started_at, paused_at, paused_seconds, elapsed_seconds } = sessionView.session;
  const startMs = Date.parse(started_at);
  if (Number.isNaN(startMs)) return elapsed_seconds;
  const refMs = paused_at ? Date.parse(paused_at) : Date.now();
  if (Number.isNaN(refMs)) return elapsed_seconds;
  return Math.max(0, Math.floor((refMs - startMs) / 1000) - (paused_seconds || 0));
}

function playSoftBellChime() {
  try {
    const AudioCtx = window.AudioContext || (window as unknown as { webkitAudioContext: typeof AudioContext }).webkitAudioContext;
    if (!AudioCtx) return;
    const ctx = new AudioCtx();
    const osc = ctx.createOscillator();
    const gain = ctx.createGain();
    osc.type = "sine";
    osc.frequency.setValueAtTime(528, ctx.currentTime);
    gain.gain.setValueAtTime(0.0001, ctx.currentTime);
    gain.gain.exponentialRampToValueAtTime(0.12, ctx.currentTime + 0.04);
    gain.gain.exponentialRampToValueAtTime(0.0001, ctx.currentTime + 1.1);
    osc.connect(gain);
    gain.connect(ctx.destination);
    osc.start();
    osc.stop(ctx.currentTime + 1.15);
  } catch {
    // ignore audio autoplay restrictions
  }
}

export default function App() {
  const [activeView, setActiveView] = useState<ActiveView>({ kind: "today" });
  const [counts, setCounts] = useState<SidebarCounts>(emptyCounts);
  const [structure, setStructure] = useState<StructureSummary>(emptyStructure);
  const [todayView, setTodayView] = useState<TodayView | null>(null);
  const [tasks, setTasks] = useState<Task[]>([]);
  const [openTasksForPicker, setOpenTasksForPicker] = useState<Task[]>([]);
  const [eisenhower, setEisenhower] = useState<EisenhowerMatrix | null>(null);
  const [habits, setHabits] = useState<HabitWithStats[]>([]);
  const [focusOverview, setFocusOverview] = useState<FocusOverview | null>(null);
  const [countdowns, setCountdowns] = useState<CountdownView[]>([]);
  const [trash, setTrash] = useState<TrashBundle | null>(null);
  const [expandedTaskId, setExpandedTaskId] = useState<string | null>(null);
  const [quickModalOpen, setQuickModalOpen] = useState(false);
  const [newSectionName, setNewSectionName] = useState("");
  const [newSubprojectName, setNewSubprojectName] = useState("");
  const [newProjectTag, setNewProjectTag] = useState("");
  const [showSectionForm, setShowSectionForm] = useState(false);
  const [showSubprojectForm, setShowSubprojectForm] = useState(false);
  const [confirmKey, setConfirmKey] = useState<string | null>(null);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const [todayIso, setTodayIso] = useState(localTodayIso);

  // Wall-clock driven focus timer state (persisted across reloads and resilient to App Nap)
  const [activeFocus, setActiveFocus] = useState<FocusSessionView | null>(null);
  const [elapsedSeconds, setElapsedSeconds] = useState(0);
  const [breakEndsAtMs, setBreakEndsAtMs] = useState<number | null>(null);
  const [breakTotalSeconds, setBreakTotalSeconds] = useState(300);
  const [breakRemainingSeconds, setBreakRemainingSeconds] = useState<number | null>(null);
  const [completedCycles, setCompletedCycles] = useState(0);
  const autoFinishingRef = useRef(false);
  const finishingFocusRef = useRef(false);
  const refreshSeqRef = useRef(0);

  const [dark, setDark] = useState(() => {
    const saved = localStorage.getItem("tasks-theme");
    if (saved === "dark") return true;
    if (saved === "light") return false;
    return window.matchMedia?.("(prefers-color-scheme: dark)").matches ?? false;
  });

  useEffect(() => {
    document.documentElement.setAttribute("data-theme", dark ? "dark" : "light");
    localStorage.setItem("tasks-theme", dark ? "dark" : "light");
  }, [dark]);

  const runAction = useCallback(async (fn: () => Promise<void>) => {
    try {
      setErrorMsg(null);
      await fn();
    } catch (err) {
      setErrorMsg(String(err));
    }
  }, []);

  const syncActiveFocusFromBackend = useCallback((incoming: FocusSessionView | null) => {
    setActiveFocus(incoming);
    if (!incoming) {
      setElapsedSeconds(0);
    } else {
      setElapsedSeconds(computeWallElapsed(incoming));
    }
  }, []);

  const refresh = useCallback(async () => {
    const seq = ++refreshSeqRef.current;
    try {
      setErrorMsg(null);
      const [nextCounts, nextStructure] = await Promise.all([
        api.getSidebarCounts(),
        api.getStructure(),
      ]);
      if (seq !== refreshSeqRef.current) return;
      setCounts(nextCounts);
      setStructure(nextStructure);

      if (activeView.kind === "today") {
        const tv = await api.getToday();
        if (seq !== refreshSeqRef.current) return;
        setTodayView(tv);
        syncActiveFocusFromBackend(tv.active_focus);
        return;
      }

      if (activeView.kind === "focus") {
        const [ov, openList, habitList] = await Promise.all([
          api.getFocusOverview(),
          api.listOpenTasks(),
          api.listHabits(false),
        ]);
        if (seq !== refreshSeqRef.current) return;
        setFocusOverview(ov);
        setOpenTasksForPicker(openList);
        setHabits(habitList);
        syncActiveFocusFromBackend(ov.active_session);
        return;
      }

      // Sync active focus session across ALL views so MCP endings are reflected immediately
      const focusPromise = nextCounts.active_focus
        ? api.getFocusOverview().then((ov) => ov.active_session)
        : Promise.resolve(null);

      if (activeView.kind === "eisenhower") {
        const [mat, af] = await Promise.all([api.getEisenhower(), focusPromise]);
        if (seq !== refreshSeqRef.current) return;
        setEisenhower(mat);
        syncActiveFocusFromBackend(af);
      } else if (activeView.kind === "habits") {
        const [list, af] = await Promise.all([api.listHabits(false), focusPromise]);
        if (seq !== refreshSeqRef.current) return;
        setHabits(list);
        syncActiveFocusFromBackend(af);
      } else if (activeView.kind === "countdowns") {
        const [cds, openList, af] = await Promise.all([
          api.listCountdowns(),
          api.listOpenTasks(),
          focusPromise,
        ]);
        if (seq !== refreshSeqRef.current) return;
        setCountdowns(cds);
        setOpenTasksForPicker(openList);
        syncActiveFocusFromBackend(af);
      } else if (activeView.kind === "trash") {
        const [tr, af] = await Promise.all([api.listTrash(), focusPromise]);
        if (seq !== refreshSeqRef.current) return;
        setTrash(tr);
        syncActiveFocusFromBackend(af);
      } else {
        const viewKey =
          activeView.kind === "area" ||
          activeView.kind === "project" ||
          activeView.kind === "tag" ||
          activeView.kind === "search"
            ? activeView.kind
            : activeView.kind;
        const param =
          activeView.kind === "area" || activeView.kind === "project"
            ? activeView.id
            : activeView.kind === "tag"
              ? activeView.name
              : activeView.kind === "search"
                ? activeView.query
                : undefined;
        const [list, af] = await Promise.all([
          api.listTasksByView(viewKey, param, false),
          focusPromise,
        ]);
        if (seq !== refreshSeqRef.current) return;
        setTasks(list);
        syncActiveFocusFromBackend(af);
      }
    } catch (err) {
      if (seq === refreshSeqRef.current) setErrorMsg(String(err));
    }
  }, [activeView, syncActiveFocusFromBackend]);

  useEffect(() => {
    void refresh();
  }, [refresh, todayIso]);

  // Midnight rollover check (refreshes Today automatically at 00:00)
  useEffect(() => {
    const id = window.setInterval(() => {
      const nowIso = localTodayIso();
      setTodayIso((prev) => (prev === nowIso ? prev : nowIso));
    }, 30_000);
    return () => window.clearInterval(id);
  }, []);

  // Live refresh when external processes (such as `tasks-mcp` in T3 Code) mutate SQLite WAL.
  // Uses a cancellation flag so React StrictMode never leaks a listener.
  useEffect(() => {
    let cancelled = false;
    let unlisten: (() => void) | undefined;
    api
      .onExternalDbChange(() => {
        if (!cancelled) void refresh();
      })
      .then((fn) => {
        if (cancelled) {
          fn();
        } else {
          unlisten = fn;
        }
      })
      .catch(() => {});
    return () => {
      cancelled = true;
      unlisten?.();
    };
  }, [refresh]);

  const finishActiveFocus = useCallback(
    async (completed: boolean) => {
      if (!activeFocus || finishingFocusRef.current) return;
      finishingFocusRef.current = true;
      let elapsed = Math.max(1, computeWallElapsed(activeFocus));
      if (
        activeFocus.session.mode === "pomodoro" &&
        activeFocus.session.planned_seconds !== null
      ) {
        elapsed = Math.min(elapsed, activeFocus.session.planned_seconds);
      }
      const id = activeFocus.session.id;
      const mode = activeFocus.session.mode;
      try {
        await runAction(async () => {
          await api.finishFocusSession({ id, elapsed_seconds: elapsed, completed });
          setActiveFocus(null);
          setElapsedSeconds(0);
          if (completed && mode === "pomodoro") {
            setCompletedCycles((c) => c + 1);
            playSoftBellChime();
          }
          await refresh();
        });
      } finally {
        finishingFocusRef.current = false;
      }
    },
    [activeFocus, refresh, runAction],
  );

  // Wall-clock tick for active focus session (accurate even after App Nap or hidden tab)
  const focusPaused = activeFocus?.session.paused_at !== null && activeFocus !== null;
  useEffect(() => {
    if (!activeFocus || focusPaused) return;
    const sync = () => setElapsedSeconds(computeWallElapsed(activeFocus));
    sync();
    const timer = window.setInterval(sync, 1000);
    const onVisible = () => {
      if (document.visibilityState === "visible") sync();
    };
    document.addEventListener("visibilitychange", onVisible);
    return () => {
      window.clearInterval(timer);
      document.removeEventListener("visibilitychange", onVisible);
    };
  }, [activeFocus, focusPaused]);

  // Auto-complete Pomodoro when reaching planned_seconds
  useEffect(() => {
    if (
      activeFocus &&
      !focusPaused &&
      activeFocus.session.mode === "pomodoro" &&
      activeFocus.session.planned_seconds !== null &&
      elapsedSeconds >= activeFocus.session.planned_seconds &&
      !autoFinishingRef.current
    ) {
      autoFinishingRef.current = true;
      void finishActiveFocus(true).finally(() => {
        autoFinishingRef.current = false;
      });
    }
  }, [activeFocus, focusPaused, elapsedSeconds, finishActiveFocus]);

  // Wall-clock break timer
  useEffect(() => {
    if (breakEndsAtMs === null) {
      setBreakRemainingSeconds(null);
      return;
    }
    const tick = () => {
      const rem = Math.max(0, Math.ceil((breakEndsAtMs - Date.now()) / 1000));
      if (rem <= 0) {
        setBreakEndsAtMs(null);
        setBreakRemainingSeconds(null);
        playSoftBellChime();
      } else {
        setBreakRemainingSeconds(rem);
      }
    };
    tick();
    const timer = window.setInterval(tick, 1000);
    return () => window.clearInterval(timer);
  }, [breakEndsAtMs]);

  const handleStartFocus = async (params: {
    mode: FocusMode;
    plannedMinutes?: number;
    taskId?: string | null;
    habitId?: string | null;
  }) => {
    await runAction(async () => {
      const started = await api.startFocusSession({
        mode: params.mode,
        planned_minutes: params.plannedMinutes ?? null,
        task_id: params.taskId ?? null,
        habit_id: params.habitId ?? null,
      });
      setBreakEndsAtMs(null);
      setActiveFocus(started);
      setElapsedSeconds(0);
      await refresh();
    });
  };

  const handleTogglePause = async () => {
    if (!activeFocus) return;
    await runAction(async () => {
      const updated = activeFocus.session.paused_at
        ? await api.resumeFocusSession(activeFocus.session.id)
        : await api.pauseFocusSession(activeFocus.session.id);
      syncActiveFocusFromBackend(updated);
    });
  };

  const handleQuickStartFocusForTask = async (taskId: string) => {
    await handleStartFocus({ mode: "pomodoro", taskId });
    setActiveView({ kind: "focus" });
  };

  const handleQuickStartFocusForHabit = async (habitId: string) => {
    await handleStartFocus({ mode: "pomodoro", habitId });
    setActiveView({ kind: "focus" });
  };

  const displayFocusSeconds = activeFocus
    ? activeFocus.session.mode === "pomodoro" && activeFocus.session.planned_seconds !== null
      ? Math.max(0, activeFocus.session.planned_seconds - elapsedSeconds)
      : elapsedSeconds
    : 0;

  // Global keyboard shortcuts
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      const target = e.target as HTMLElement | null;
      const isEditing =
        target &&
        (target.tagName === "INPUT" ||
          target.tagName === "TEXTAREA" ||
          target.tagName === "SELECT" ||
          target.isContentEditable);

      if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "k") {
        e.preventDefault();
        setQuickModalOpen((open) => !open);
        return;
      }
      if (!isEditing && e.key.toLowerCase() === "n") {
        e.preventDefault();
        setQuickModalOpen(true);
        return;
      }
      if (e.key === "Escape") {
        if (quickModalOpen) {
          setQuickModalOpen(false);
        } else if (confirmKey) {
          setConfirmKey(null);
        }
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [quickModalOpen, confirmKey]);

  const renderTaskRows = (list: Task[], showProjectCrumb = true) => (
    <div className="space-y-0.5">
      {list.map((task) => (
        <TaskRow
          key={task.id}
          task={task}
          structure={structure}
          expanded={expandedTaskId === task.id}
          onToggleExpand={() =>
            setExpandedTaskId((curr) => (curr === task.id ? null : task.id))
          }
          onChanged={() => void refresh()}
          onStartFocus={(id) => void handleQuickStartFocusForTask(id)}
          onError={(msg) => setErrorMsg(msg)}
          showProjectCrumb={showProjectCrumb}
        />
      ))}
    </div>
  );

  const renderConfirmButton = (
    keyId: string,
    label: string,
    onConfirm: () => Promise<void>,
    danger = true,
  ) => {
    if (confirmKey === keyId) {
      return (
        <span className="inline-flex items-center gap-1.5 text-xs">
          <button
            type="button"
            onClick={() =>
              void runAction(async () => {
                setConfirmKey(null);
                await onConfirm();
                await refresh();
              })
            }
            className="px-2 py-0.5 rounded font-medium cursor-pointer"
            style={{ backgroundColor: "var(--p1)", color: "#ffffff" }}
          >
            Confirmar
          </button>
          <button
            type="button"
            onClick={() => setConfirmKey(null)}
            className="px-1.5 py-0.5 rounded cursor-pointer"
            style={{ color: "var(--ink-muted)" }}
          >
            Cancelar
          </button>
        </span>
      );
    }
    return (
      <button
        type="button"
        onClick={() => setConfirmKey(keyId)}
        className="text-xs px-2 py-0.5 rounded cursor-pointer hover:bg-[var(--p1-soft)]"
        style={{ color: danger ? "var(--p1)" : "var(--ink-muted)" }}
      >
        {label}
      </button>
    );
  };

  const renderTodayContent = () => {
    if (!todayView) return null;
    const isEmpty =
      todayView.overdue_tasks.length === 0 &&
      todayView.today_tasks.length === 0 &&
      todayView.deadline_alerts.length === 0;

    return (
      <div className="max-w-[760px] mx-auto">
        <header className="mb-5 flex flex-wrap items-start justify-between gap-3">
          <div>
            <h1 className="paper-heading text-[24px] font-semibold">Hoje</h1>
            <p className="text-xs mt-0.5 tabular" style={{ color: "var(--ink-muted)" }}>
              {new Date().toLocaleDateString("pt-BR", {
                weekday: "long",
                day: "numeric",
                month: "long",
              })}
            </p>
          </div>

          {todayView.pinned_countdowns.length > 0 && (
            <div className="flex flex-wrap items-center gap-2">
              {todayView.pinned_countdowns.slice(0, 3).map((cd) => {
                const label =
                  cd.countdown.direction === "up"
                    ? `${Math.max(0, cd.days_delta)}d`
                    : cd.days_delta === 0
                      ? "Hoje"
                      : cd.days_delta > 0
                        ? `${cd.days_delta}d`
                        : `${Math.abs(cd.days_delta)}d atrás`;
                return (
                  <button
                    key={cd.countdown.id}
                    type="button"
                    onClick={() => setActiveView({ kind: "countdowns" })}
                    className="inline-flex items-center gap-2 px-2.5 py-1 rounded-md border text-xs cursor-pointer hover:bg-[var(--paper-hover)]"
                    style={{
                      backgroundColor: "var(--paper-sheet)",
                      borderColor: "var(--hairline)",
                    }}
                  >
                    <HourglassIcon className="w-3.5 h-3.5 text-[var(--ink-muted)]" />
                    <span style={{ color: "var(--ink-secondary)" }}>{cd.countdown.title}</span>
                    <span
                      className="font-semibold tabular"
                      style={{
                        color:
                          cd.countdown.direction === "down" && cd.days_delta <= 3
                            ? "var(--p1)"
                            : "var(--ink)",
                      }}
                    >
                      {label}
                    </span>
                  </button>
                );
              })}
            </div>
          )}
        </header>

        <div className="mb-6">
          <QuickAdd
            existingProjects={structure.projects}
            defaultScheduleState="scheduled"
            defaultPlannedDate={todayIso}
            onCreated={() => void refresh()}
            onError={(msg) => setErrorMsg(msg)}
          />
        </div>

        {todayView.habits_today.length > 0 && (
          <section className="mb-6">
            <div className="flex items-center justify-between mb-2 px-1">
              <h2 className="text-xs font-semibold" style={{ color: "var(--ink-muted)" }}>
                Hábitos de hoje
              </h2>
              <button
                type="button"
                onClick={() => setActiveView({ kind: "habits" })}
                className="text-xs cursor-pointer hover:underline"
                style={{ color: "var(--ink-muted)" }}
              >
                Ver todos
              </button>
            </div>
            <div className="flex flex-wrap gap-2">
              {todayView.habits_today.map((item) => {
                const { habit } = item;
                const status = item.today_checkin?.status ?? null;
                const val = item.today_checkin?.value ?? 0;
                const isDone = status === "done";
                const isSkipped = status === "skipped";
                const quantTarget = habit.goal.kind === "quantitative" ? habit.goal.target : 1;
                const quantUnit = habit.goal.kind === "quantitative" ? habit.goal.unit : "";
                const stepDelta = quantTarget >= 10 ? 5 : quantTarget >= 2 ? 0.5 : 1;

                return (
                  <button
                    key={habit.id}
                    type="button"
                    onClick={() =>
                      void runAction(async () => {
                        if (habit.goal.kind === "binary") {
                          if (isDone) {
                            await api.clearHabitCheckin(habit.id, todayIso);
                          } else {
                            await api.checkinHabit({
                              habit_id: habit.id,
                              date: todayIso,
                              status: "done",
                            });
                          }
                        } else {
                          await api.checkinHabit({
                            habit_id: habit.id,
                            date: todayIso,
                            delta: stepDelta,
                          });
                        }
                        await refresh();
                      })
                    }
                    className="inline-flex items-center gap-2 px-3 py-1.5 rounded-md border text-xs cursor-pointer transition-colors hover:bg-[var(--paper-hover)]"
                    style={{
                      backgroundColor: isDone ? "var(--accent-soft)" : "var(--paper-sheet)",
                      borderColor: isDone ? "var(--accent)" : "var(--hairline)",
                      color: isDone
                        ? "var(--accent)"
                        : isSkipped
                          ? "var(--ink-muted)"
                          : "var(--ink)",
                    }}
                  >
                    <span
                      className="w-4 h-4 rounded-full flex items-center justify-center shrink-0"
                      style={{
                        border: `1.4px solid ${isDone ? "var(--accent)" : "var(--hairline-strong)"}`,
                        backgroundColor: isDone ? "var(--accent)" : "transparent",
                        color: isDone ? "#ffffff" : "var(--ink-muted)",
                      }}
                    >
                      {isDone ? (
                        <CheckIcon className="w-2.5 h-2.5" />
                      ) : habit.goal.kind === "quantitative" ? (
                        <PlusIcon className="w-2.5 h-2.5" />
                      ) : null}
                    </span>
                    <span className={isSkipped ? "line-through" : "font-medium"}>
                      {habit.name}
                    </span>
                    {habit.goal.kind === "quantitative" && (
                      <span className="tabular opacity-85">
                        {val}/{quantTarget} {quantUnit}
                      </span>
                    )}
                  </button>
                );
              })}
            </div>
          </section>
        )}

        {todayView.overdue_tasks.length > 0 && (
          <section className="mb-6">
            <h2 className="text-xs font-semibold mb-2 px-2.5" style={{ color: "var(--p1)" }}>
              Planejadas de dias anteriores
            </h2>
            {renderTaskRows(todayView.overdue_tasks)}
          </section>
        )}

        {todayView.today_tasks.length > 0 && (
          <section className="mb-6">{renderTaskRows(todayView.today_tasks)}</section>
        )}

        {todayView.deadline_alerts.length > 0 && (
          <section className="mt-6 pt-4 border-t" style={{ borderColor: "var(--hairline)" }}>
            <h2
              className="text-xs font-semibold mb-2 px-2.5 inline-flex items-center gap-1.5"
              style={{ color: "var(--p3)" }}
            >
              <FlagIcon />
              Prazos se aproximando
            </h2>
            {renderTaskRows(todayView.deadline_alerts)}
          </section>
        )}

        {isEmpty && (
          <div className="py-14 text-center">
            <p className="text-sm" style={{ color: "var(--ink-secondary)" }}>
              Nenhuma tarefa pendente para hoje.
            </p>
            <p className="text-xs mt-1" style={{ color: "var(--ink-muted)" }}>
              Use a barra acima ou pressione N para capturar com linguagem natural.
            </p>
          </div>
        )}
      </div>
    );
  };

  const renderProjectContent = (projectId: string) => {
    const project = structure.projects.find((p) => p.id === projectId);
    if (!project) {
      return (
        <div className="max-w-[760px] mx-auto py-12 text-sm" style={{ color: "var(--ink-muted)" }}>
          Projeto não encontrado.
        </div>
      );
    }

    const parent = project.parent_project_id
      ? structure.projects.find((p) => p.id === project.parent_project_id)
      : null;
    const childProjects = structure.projects.filter((p) => p.parent_project_id === project.id);
    const sections = structure.sections.filter((s) => s.project_id === project.id);
    const activeSectionIds = new Set(sections.map((s) => s.id));
    const unsectioned = tasks.filter(
      (t) => !t.section_id || !activeSectionIds.has(t.section_id),
    );
    const isTopLevel = !project.parent_project_id;
    const isSomedayProject = project.schedule_state === "someday";

    return (
      <div className="max-w-[760px] mx-auto">
        <header className="mb-5">
          {parent && (
            <button
              type="button"
              onClick={() => setActiveView({ kind: "project", id: parent.id })}
              className="text-xs mb-1 cursor-pointer hover:underline"
              style={{ color: "var(--ink-muted)" }}
            >
              {parent.name}
            </button>
          )}
          <div className="flex flex-wrap items-center justify-between gap-3">
            <div className="flex items-center gap-2.5 flex-wrap">
              <ProgressRing
                done={project.progress_done}
                total={project.progress_total}
                size={20}
              />
              <h1 className="paper-heading text-[24px] font-semibold">{project.name}</h1>
              {isSomedayProject && (
                <span
                  className="text-xs px-2 py-0.5 rounded"
                  style={{ backgroundColor: "var(--p4-soft)", color: "var(--ink-secondary)" }}
                >
                  Algum dia
                </span>
              )}
              {project.deadline && (
                <span
                  className="inline-flex items-center gap-1 text-xs tabular px-2 py-0.5 rounded"
                  style={{ backgroundColor: "var(--p3-soft)", color: "var(--p3)" }}
                >
                  <FlagIcon className="w-3 h-3" />
                  Prazo {formatShortDate(project.deadline, todayIso)}
                </span>
              )}
            </div>

            <div className="flex items-center gap-2 text-xs flex-wrap">
              <button
                type="button"
                onClick={() =>
                  void runAction(async () => {
                    await api.updateProject(project.id, {
                      schedule_state: isSomedayProject ? "anytime" : "someday",
                    });
                    await refresh();
                  })
                }
                className="px-2 py-1 rounded border border-[var(--hairline)] cursor-pointer hover:bg-[var(--paper-hover)]"
                style={{ color: "var(--ink-secondary)" }}
              >
                {isSomedayProject ? "Ativar projeto" : "Estacionar em Algum dia"}
              </button>
              {isTopLevel && (
                <button
                  type="button"
                  onClick={() => setShowSubprojectForm((v) => !v)}
                  className="px-2 py-1 rounded border border-[var(--hairline)] cursor-pointer hover:bg-[var(--paper-hover)]"
                >
                  + Subprojeto
                </button>
              )}
              <button
                type="button"
                onClick={() => setShowSectionForm((v) => !v)}
                className="px-2 py-1 rounded border border-[var(--hairline)] cursor-pointer hover:bg-[var(--paper-hover)]"
              >
                + Seção
              </button>
              <button
                type="button"
                onClick={() =>
                  void runAction(async () => {
                    await api.completeProject(project.id, false);
                    setActiveView({ kind: "today" });
                    await refresh();
                  })
                }
                className="px-2 py-1 rounded border border-[var(--hairline)] cursor-pointer hover:bg-[var(--paper-hover)]"
                style={{ color: "var(--accent)" }}
              >
                Concluir projeto
              </button>
            </div>
          </div>

          <div className="mt-2.5 flex flex-wrap items-center gap-1.5 text-xs">
            {project.tags.map((tag) => (
              <span
                key={tag.id}
                className="inline-flex items-center gap-1 px-2 py-0.5 rounded"
                style={{ backgroundColor: "var(--p4-soft)", color: "var(--ink-secondary)" }}
              >
                @{tag.name}
                <button
                  type="button"
                  aria-label={`Remover tag ${tag.name}`}
                  onClick={() =>
                    void runAction(async () => {
                      const next = project.tags
                        .map((t) => t.name)
                        .filter((n) => n !== tag.name);
                      await api.updateProject(project.id, { tag_names: next });
                      await refresh();
                    })
                  }
                  className="cursor-pointer opacity-70 hover:opacity-100"
                >
                  ×
                </button>
              </span>
            ))}
            <form
              onSubmit={(e) => {
                e.preventDefault();
                const clean = newProjectTag.trim().replace(/^@/, "");
                if (!clean) return;
                void runAction(async () => {
                  const next = Array.from(
                    new Set([...project.tags.map((t) => t.name), clean]),
                  );
                  await api.updateProject(project.id, { tag_names: next });
                  setNewProjectTag("");
                  await refresh();
                });
              }}
              className="inline-flex items-center"
            >
              <input
                type="text"
                value={newProjectTag}
                onChange={(e) => setNewProjectTag(e.target.value)}
                placeholder="+ @tag do projeto"
                aria-label="Adicionar tag ao projeto"
                className="w-32 px-1.5 py-0.5 rounded bg-transparent border border-transparent focus:border-[var(--hairline)] outline-none"
                style={{ color: "var(--ink-muted)" }}
              />
            </form>
          </div>
        </header>

        {showSubprojectForm && isTopLevel && (
          <form
            onSubmit={(e) => {
              e.preventDefault();
              if (!newSubprojectName.trim()) return;
              void runAction(async () => {
                await api.createProject({
                  name: newSubprojectName.trim(),
                  parent_project_id: project.id,
                });
                setNewSubprojectName("");
                setShowSubprojectForm(false);
                await refresh();
              });
            }}
            className="mb-4 flex items-center gap-2 p-2.5 rounded-lg border border-[var(--hairline)]"
            style={{ backgroundColor: "var(--paper-sheet)" }}
          >
            <input
              type="text"
              autoFocus
              value={newSubprojectName}
              onChange={(e) => setNewSubprojectName(e.target.value)}
              placeholder="Nome do subprojeto (ex: Mecânica dos Fluidos)..."
              className="flex-1 text-sm bg-transparent outline-none"
            />
            <button
              type="submit"
              className="text-xs px-2.5 py-1 rounded cursor-pointer"
              style={{ backgroundColor: "var(--accent-bg)", color: "#ffffff" }}
            >
              Criar
            </button>
          </form>
        )}

        {showSectionForm && (
          <form
            onSubmit={(e) => {
              e.preventDefault();
              if (!newSectionName.trim()) return;
              void runAction(async () => {
                await api.createSection(project.id, newSectionName.trim());
                setNewSectionName("");
                setShowSectionForm(false);
                await refresh();
              });
            }}
            className="mb-4 flex items-center gap-2 p-2.5 rounded-lg border border-[var(--hairline)]"
            style={{ backgroundColor: "var(--paper-sheet)" }}
          >
            <input
              type="text"
              autoFocus
              value={newSectionName}
              onChange={(e) => setNewSectionName(e.target.value)}
              placeholder="Nome da seção (ex: Prova 1)..."
              className="flex-1 text-sm bg-transparent outline-none"
            />
            <button
              type="submit"
              className="text-xs px-2.5 py-1 rounded cursor-pointer"
              style={{ backgroundColor: "var(--accent-bg)", color: "#ffffff" }}
            >
              Criar
            </button>
          </form>
        )}

        {childProjects.length > 0 && (
          <div className="mb-6 grid grid-cols-1 sm:grid-cols-2 gap-2">
            {childProjects.map((child) => (
              <button
                key={child.id}
                type="button"
                onClick={() => setActiveView({ kind: "project", id: child.id })}
                className="flex items-center gap-2.5 px-3 py-2 rounded-md border text-left cursor-pointer transition-colors hover:bg-[var(--paper-hover)]"
                style={{
                  backgroundColor: "var(--paper-sheet)",
                  borderColor: "var(--hairline)",
                }}
              >
                <ProgressRing done={child.progress_done} total={child.progress_total} />
                <span className="flex-1 text-sm font-medium truncate">{child.name}</span>
                <span className="text-xs tabular" style={{ color: "var(--ink-muted)" }}>
                  {child.progress_done}/{child.progress_total}
                </span>
              </button>
            ))}
          </div>
        )}

        <div className="mb-6">
          <QuickAdd
            existingProjects={structure.projects}
            defaultProjectId={project.id}
            defaultScheduleState="anytime"
            placeholder={`Nova tarefa em ${project.name}...`}
            onCreated={() => void refresh()}
            onError={(msg) => setErrorMsg(msg)}
          />
        </div>

        {unsectioned.length > 0 && <div className="mb-6">{renderTaskRows(unsectioned, false)}</div>}

        {sections.map((section) => {
          const secTasks = tasks.filter((t) => t.section_id === section.id);
          return (
            <section key={section.id} className="mb-6">
              <div
                className="flex items-center justify-between pb-1.5 mb-2 border-b"
                style={{ borderColor: "var(--hairline)" }}
              >
                <h2 className="text-sm font-semibold" style={{ color: "var(--accent)" }}>
                  {section.name}
                </h2>
                {renderConfirmButton(
                  `sec:${section.id}`,
                  "Remover",
                  async () => {
                    await api.softDeleteSection(section.id);
                  },
                  false,
                )}
              </div>
              {secTasks.length > 0 ? (
                renderTaskRows(secTasks, false)
              ) : (
                <p className="text-xs px-2.5 py-2" style={{ color: "var(--ink-muted)" }}>
                  Sem tarefas nesta seção
                </p>
              )}
            </section>
          );
        })}
      </div>
    );
  };

  const renderTrashContent = () => {
    if (!trash) return null;
    const total =
      trash.tasks.length +
      trash.projects.length +
      trash.areas.length +
      trash.sections.length +
      trash.checklist_items.length +
      trash.habits.length +
      trash.habit_checkins.length +
      trash.countdowns.length;

    return (
      <div className="max-w-[760px] mx-auto">
        <header className="mb-5 flex items-baseline justify-between gap-4">
          <div>
            <h1 className="paper-heading text-[24px] font-semibold">Lixeira</h1>
            <p className="text-xs mt-0.5" style={{ color: "var(--ink-muted)" }}>
              Itens excluídos manualmente ou via MCP permanecem aqui até você restaurar ou esvaziar.
            </p>
          </div>
          {total > 0 &&
            renderConfirmButton("empty-trash", "Esvaziar lixeira", async () => {
              await api.emptyTrash();
            })}
        </header>

        {total === 0 ? (
          <p className="py-16 text-center text-sm" style={{ color: "var(--ink-muted)" }}>
            A lixeira está vazia.
          </p>
        ) : (
          <div className="space-y-4">
            {trash.tasks.length > 0 && (
              <section className="space-y-1">
                <h2 className="text-xs font-semibold mb-1.5" style={{ color: "var(--ink-muted)" }}>
                  Tarefas
                </h2>
                {trash.tasks.map((t) => (
                  <div
                    key={t.id}
                    className="flex items-center justify-between px-3 py-2 rounded-md border"
                    style={{
                      backgroundColor: "var(--paper-sheet)",
                      borderColor: "var(--hairline)",
                    }}
                  >
                    <span className="text-sm" style={{ color: "var(--ink-secondary)" }}>
                      {t.title}
                    </span>
                    <div className="flex items-center gap-2 text-xs">
                      <button
                        type="button"
                        onClick={() =>
                          void runAction(async () => {
                            await api.restoreTask(t.id);
                            await refresh();
                          })
                        }
                        className="px-2 py-0.5 rounded cursor-pointer hover:bg-[var(--paper-hover)]"
                        style={{ color: "var(--accent)" }}
                      >
                        Restaurar
                      </button>
                      {renderConfirmButton(`purge-t:${t.id}`, "Apagar", async () => {
                        await api.purgeTask(t.id);
                      })}
                    </div>
                  </div>
                ))}
              </section>
            )}

            {trash.habits.length > 0 && (
              <section className="space-y-1">
                <h2 className="text-xs font-semibold mb-1.5" style={{ color: "var(--ink-muted)" }}>
                  Hábitos
                </h2>
                {trash.habits.map((h) => (
                  <div
                    key={h.id}
                    className="flex items-center justify-between px-3 py-2 rounded-md border"
                    style={{
                      backgroundColor: "var(--paper-sheet)",
                      borderColor: "var(--hairline)",
                    }}
                  >
                    <span className="text-sm">{h.name}</span>
                    <div className="flex items-center gap-2 text-xs">
                      <button
                        type="button"
                        onClick={() =>
                          void runAction(async () => {
                            await api.restoreHabit(h.id);
                            await refresh();
                          })
                        }
                        className="px-2 py-0.5 rounded cursor-pointer"
                        style={{ color: "var(--accent)" }}
                      >
                        Restaurar
                      </button>
                      {renderConfirmButton(`purge-h:${h.id}`, "Apagar", async () => {
                        await api.purgeHabit(h.id);
                      })}
                    </div>
                  </div>
                ))}
              </section>
            )}

            {trash.countdowns.length > 0 && (
              <section className="space-y-1">
                <h2 className="text-xs font-semibold mb-1.5" style={{ color: "var(--ink-muted)" }}>
                  Countdowns
                </h2>
                {trash.countdowns.map((c) => (
                  <div
                    key={c.id}
                    className="flex items-center justify-between px-3 py-2 rounded-md border"
                    style={{
                      backgroundColor: "var(--paper-sheet)",
                      borderColor: "var(--hairline)",
                    }}
                  >
                    <span className="text-sm">{c.title}</span>
                    <div className="flex items-center gap-2 text-xs">
                      <button
                        type="button"
                        onClick={() =>
                          void runAction(async () => {
                            await api.restoreCountdown(c.id);
                            await refresh();
                          })
                        }
                        className="px-2 py-0.5 rounded cursor-pointer"
                        style={{ color: "var(--accent)" }}
                      >
                        Restaurar
                      </button>
                      {renderConfirmButton(`purge-c:${c.id}`, "Apagar", async () => {
                        await api.purgeCountdown(c.id);
                      })}
                    </div>
                  </div>
                ))}
              </section>
            )}

            {trash.projects.length > 0 && (
              <section className="space-y-1">
                <h2 className="text-xs font-semibold mb-1.5" style={{ color: "var(--ink-muted)" }}>
                  Projetos
                </h2>
                {trash.projects.map((p) => (
                  <div
                    key={p.id}
                    className="flex items-center justify-between px-3 py-2 rounded-md border"
                    style={{
                      backgroundColor: "var(--paper-sheet)",
                      borderColor: "var(--hairline)",
                    }}
                  >
                    <span className="text-sm">{p.name}</span>
                    <div className="flex items-center gap-2 text-xs">
                      <button
                        type="button"
                        onClick={() =>
                          void runAction(async () => {
                            await api.restoreProject(p.id);
                            await refresh();
                          })
                        }
                        className="px-2 py-0.5 rounded cursor-pointer"
                        style={{ color: "var(--accent)" }}
                      >
                        Restaurar
                      </button>
                      {renderConfirmButton(`purge-p:${p.id}`, "Apagar", async () => {
                        await api.purgeProject(p.id);
                      })}
                    </div>
                  </div>
                ))}
              </section>
            )}

            {trash.areas.length > 0 && (
              <section className="space-y-1">
                <h2 className="text-xs font-semibold mb-1.5" style={{ color: "var(--ink-muted)" }}>
                  Áreas
                </h2>
                {trash.areas.map((a) => (
                  <div
                    key={a.id}
                    className="flex items-center justify-between px-3 py-2 rounded-md border"
                    style={{
                      backgroundColor: "var(--paper-sheet)",
                      borderColor: "var(--hairline)",
                    }}
                  >
                    <span className="text-sm">{a.name}</span>
                    <div className="flex items-center gap-2 text-xs">
                      <button
                        type="button"
                        onClick={() =>
                          void runAction(async () => {
                            await api.restoreArea(a.id);
                            await refresh();
                          })
                        }
                        className="px-2 py-0.5 rounded cursor-pointer"
                        style={{ color: "var(--accent)" }}
                      >
                        Restaurar
                      </button>
                      {renderConfirmButton(`purge-a:${a.id}`, "Apagar", async () => {
                        await api.purgeArea(a.id);
                      })}
                    </div>
                  </div>
                ))}
              </section>
            )}

            {trash.sections.length > 0 && (
              <section className="space-y-1">
                <h2 className="text-xs font-semibold mb-1.5" style={{ color: "var(--ink-muted)" }}>
                  Seções
                </h2>
                {trash.sections.map((s) => (
                  <div
                    key={s.id}
                    className="flex items-center justify-between px-3 py-2 rounded-md border"
                    style={{
                      backgroundColor: "var(--paper-sheet)",
                      borderColor: "var(--hairline)",
                    }}
                  >
                    <span className="text-sm">{s.name}</span>
                    <div className="flex items-center gap-2 text-xs">
                      <button
                        type="button"
                        onClick={() =>
                          void runAction(async () => {
                            await api.restoreSection(s.id);
                            await refresh();
                          })
                        }
                        className="px-2 py-0.5 rounded cursor-pointer"
                        style={{ color: "var(--accent)" }}
                      >
                        Restaurar
                      </button>
                      {renderConfirmButton(`purge-s:${s.id}`, "Apagar", async () => {
                        await api.purgeSection(s.id);
                      })}
                    </div>
                  </div>
                ))}
              </section>
            )}

            {trash.checklist_items.length > 0 && (
              <section className="space-y-1">
                <h2 className="text-xs font-semibold mb-1.5" style={{ color: "var(--ink-muted)" }}>
                  Passos de checklist
                </h2>
                {trash.checklist_items.map((item) => (
                  <div
                    key={item.id}
                    className="flex items-center justify-between px-3 py-2 rounded-md border"
                    style={{
                      backgroundColor: "var(--paper-sheet)",
                      borderColor: "var(--hairline)",
                    }}
                  >
                    <span className="text-sm">{item.title}</span>
                    <div className="flex items-center gap-2 text-xs">
                      <button
                        type="button"
                        onClick={() =>
                          void runAction(async () => {
                            await api.restoreChecklistItem(item.id);
                            await refresh();
                          })
                        }
                        className="px-2 py-0.5 rounded cursor-pointer"
                        style={{ color: "var(--accent)" }}
                      >
                        Restaurar
                      </button>
                      {renderConfirmButton(`purge-cl:${item.id}`, "Apagar", async () => {
                        await api.purgeChecklistItem(item.id);
                      })}
                    </div>
                  </div>
                ))}
              </section>
            )}

            {trash.habit_checkins.length > 0 && (
              <section className="space-y-1">
                <h2 className="text-xs font-semibold mb-1.5" style={{ color: "var(--ink-muted)" }}>
                  Check-ins de hábitos
                </h2>
                {trash.habit_checkins.map((hc) => (
                  <div
                    key={hc.id}
                    className="flex items-center justify-between px-3 py-2 rounded-md border"
                    style={{
                      backgroundColor: "var(--paper-sheet)",
                      borderColor: "var(--hairline)",
                    }}
                  >
                    <span className="text-sm tabular">
                      {hc.date} ({hc.status})
                    </span>
                    <div className="flex items-center gap-2 text-xs">
                      <button
                        type="button"
                        onClick={() =>
                          void runAction(async () => {
                            await api.restoreHabitCheckin(hc.id);
                            await refresh();
                          })
                        }
                        className="px-2 py-0.5 rounded cursor-pointer"
                        style={{ color: "var(--accent)" }}
                      >
                        Restaurar
                      </button>
                      {renderConfirmButton(`purge-hc:${hc.id}`, "Apagar", async () => {
                        await api.purgeHabitCheckin(hc.id);
                      })}
                    </div>
                  </div>
                ))}
              </section>
            )}
          </div>
        )}
      </div>
    );
  };

  const renderGenericList = () => {
    const titles: Record<string, string> = {
      inbox: "Inbox",
      upcoming: "Próximos",
      anytime: "Qualquer hora",
      someday: "Algum dia",
      logbook: "Registro",
    };

    let heading = titles[activeView.kind] ?? "";
    let defaultAreaId: string | null = null;
    let defaultScheduleState: "inbox" | "anytime" | "someday" | null = null;

    if (activeView.kind === "area") {
      const area = structure.areas.find((a) => a.id === activeView.id);
      heading = area?.name ?? "Área";
      defaultAreaId = activeView.id;
      defaultScheduleState = "anytime";
    } else if (activeView.kind === "search") {
      heading = `Busca: "${activeView.query}"`;
    } else if (activeView.kind === "tag") {
      heading = `@${activeView.name}`;
    } else if (activeView.kind === "inbox") {
      defaultScheduleState = "inbox";
    } else if (activeView.kind === "someday") {
      defaultScheduleState = "someday";
    } else if (activeView.kind === "anytime") {
      defaultScheduleState = "anytime";
    }

    const listedProjects =
      activeView.kind === "area"
        ? structure.projects.filter((p) => p.area_id === activeView.id && !p.parent_project_id)
        : activeView.kind === "someday"
          ? structure.projects.filter((p) => p.schedule_state === "someday")
          : [];

    return (
      <div className="max-w-[760px] mx-auto">
        <header className="mb-5">
          <h1 className="paper-heading text-[24px] font-semibold">{heading}</h1>
        </header>

        {activeView.kind !== "logbook" && activeView.kind !== "search" && (
          <div className="mb-6">
            <QuickAdd
              existingProjects={structure.projects}
              defaultAreaId={defaultAreaId}
              defaultScheduleState={defaultScheduleState}
              onCreated={() => void refresh()}
              onError={(msg) => setErrorMsg(msg)}
            />
          </div>
        )}

        {listedProjects.length > 0 && (
          <div className="mb-6 grid grid-cols-1 sm:grid-cols-2 gap-2">
            {listedProjects.map((proj) => (
              <button
                key={proj.id}
                type="button"
                onClick={() => setActiveView({ kind: "project", id: proj.id })}
                className="flex items-center gap-2.5 px-3 py-2 rounded-md border text-left cursor-pointer hover:bg-[var(--paper-hover)]"
                style={{
                  backgroundColor: "var(--paper-sheet)",
                  borderColor: "var(--hairline)",
                }}
              >
                <ProgressRing done={proj.progress_done} total={proj.progress_total} />
                <span className="flex-1 text-sm font-medium truncate">{proj.name}</span>
                <span className="text-xs tabular" style={{ color: "var(--ink-muted)" }}>
                  {proj.progress_done}/{proj.progress_total}
                </span>
              </button>
            ))}
          </div>
        )}

        {tasks.length === 0 && listedProjects.length === 0 ? (
          <p className="py-16 text-center text-sm" style={{ color: "var(--ink-muted)" }}>
            Nenhuma tarefa por aqui.
          </p>
        ) : (
          renderTaskRows(tasks)
        )}
      </div>
    );
  };

  return (
    <div className="h-full flex overflow-hidden" style={{ backgroundColor: "var(--paper)" }}>
      <Sidebar
        activeView={activeView}
        onSelectView={(v) => {
          setActiveView(v);
          setExpandedTaskId(null);
          setShowSectionForm(false);
          setShowSubprojectForm(false);
          setConfirmKey(null);
        }}
        counts={counts}
        structure={structure}
        dark={dark}
        onToggleTheme={() => setDark((d) => !d)}
        onChanged={() => void refresh()}
        onError={(msg) => setErrorMsg(msg)}
        onOpenQuickAdd={() => setQuickModalOpen(true)}
      />

      <main className="flex-1 h-full overflow-y-auto subtle-scroll px-8 py-7 pb-20">
        {errorMsg && (
          <div
            role="alert"
            className="max-w-[760px] mx-auto mb-4 px-3 py-2 rounded-md text-xs border flex items-center justify-between gap-3"
            style={{
              backgroundColor: "var(--p1-soft)",
              borderColor: "var(--p1)",
              color: "var(--p1)",
            }}
          >
            <span>{errorMsg}</span>
            <button
              type="button"
              onClick={() => setErrorMsg(null)}
              aria-label="Fechar aviso"
              className="cursor-pointer font-medium"
            >
              ×
            </button>
          </div>
        )}

        {activeView.kind === "today" ? (
          renderTodayContent()
        ) : activeView.kind === "eisenhower" && eisenhower ? (
          <EisenhowerView
            matrix={eisenhower}
            structure={structure}
            onChanged={() => void refresh()}
            onError={(msg) => setErrorMsg(msg)}
          />
        ) : activeView.kind === "habits" ? (
          <HabitsView
            habits={habits}
            structure={structure}
            onChanged={() => void refresh()}
            onStartFocusForHabit={(hid) => void handleQuickStartFocusForHabit(hid)}
            onError={(msg) => setErrorMsg(msg)}
          />
        ) : activeView.kind === "focus" && focusOverview ? (
          <FocusView
            overview={focusOverview}
            openTasks={openTasksForPicker}
            habits={habits}
            activeSession={activeFocus}
            displaySeconds={displayFocusSeconds}
            elapsedSeconds={elapsedSeconds}
            paused={focusPaused}
            breakRemainingSeconds={breakRemainingSeconds}
            breakTotalSeconds={breakTotalSeconds}
            lastCompletedCycles={completedCycles}
            onStart={(p) => void handleStartFocus(p)}
            onTogglePause={() => void handleTogglePause()}
            onComplete={() => void finishActiveFocus(true)}
            onInterrupt={() => void finishActiveFocus(false)}
            onStartBreak={(mins) => {
              setBreakTotalSeconds(mins * 60);
              setBreakEndsAtMs(Date.now() + mins * 60 * 1000);
            }}
            onStopBreak={() => setBreakEndsAtMs(null)}
            onSettingsSaved={() => void refresh()}
            onError={(msg) => setErrorMsg(msg)}
          />
        ) : activeView.kind === "countdowns" ? (
          <CountdownsView
            countdowns={countdowns}
            structure={structure}
            tasksWithDeadlines={openTasksForPicker.filter((t) => t.deadline !== null)}
            onChanged={() => void refresh()}
            onError={(msg) => setErrorMsg(msg)}
          />
        ) : activeView.kind === "project" ? (
          renderProjectContent(activeView.id)
        ) : activeView.kind === "trash" ? (
          renderTrashContent()
        ) : (
          renderGenericList()
        )}
      </main>

      {activeView.kind !== "focus" && (
        <FocusMiniBar
          activeSession={activeFocus}
          breakRemainingSeconds={breakRemainingSeconds}
          displaySeconds={displayFocusSeconds}
          paused={focusPaused}
          onTogglePause={() => void handleTogglePause()}
          onComplete={() => void finishActiveFocus(true)}
          onInterrupt={() => void finishActiveFocus(false)}
          onStopBreak={() => setBreakEndsAtMs(null)}
          onOpenFocusView={() => setActiveView({ kind: "focus" })}
        />
      )}

      {/* Quick Add Floating Palette (Cmd/Ctrl+K or N) */}
      {quickModalOpen && (
        <div
          role="dialog"
          aria-modal="true"
          aria-label="Captura rápida"
          className="fixed inset-0 z-50 flex items-start justify-center pt-[18vh] px-4"
          style={{ backgroundColor: "rgba(20, 20, 18, 0.36)" }}
          onClick={() => setQuickModalOpen(false)}
        >
          <div
            className="w-full max-w-[620px] rounded-xl p-3 task-sheet"
            onClick={(e) => e.stopPropagation()}
          >
            <QuickAdd
              autoFocus
              existingProjects={structure.projects}
              onCreated={() => void refresh()}
              onError={(msg) => setErrorMsg(msg)}
              onClose={() => setQuickModalOpen(false)}
            />
          </div>
        </div>
      )}
    </div>
  );
}
