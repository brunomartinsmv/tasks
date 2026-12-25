import { useCallback, useEffect, useRef, useState } from "react";
import { api, localTodayIso } from "./api";
import { EditableName } from "./components/Common";
import { CountdownsView } from "./components/CountdownsView";
import { EisenhowerView } from "./components/EisenhowerView";
import { FocusMiniBar } from "./components/FocusMiniBar";
import { FocusView } from "./components/FocusView";
import { HabitsView } from "./components/HabitsView";
import { CheckIcon, FlagIcon, HourglassIcon, PlusIcon, TrashIcon } from "./components/Icons";
import { ProjectCard, ProjectView } from "./components/ProjectView";
import { QuickAdd } from "./components/QuickAdd";
import { Sidebar } from "./components/Sidebar";
import { TaskRow } from "./components/TaskRow";
import { TrashView } from "./components/TrashView";
import type {
  ActiveView,
  CountdownView,
  EisenhowerMatrix,
  FocusMode,
  FocusOverview,
  FocusSessionView,
  HabitWithStats,
  Project,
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

let sharedAudioCtx: AudioContext | null = null;

function playSoftBellChime() {
  try {
    const AudioCtx =
      window.AudioContext ||
      (window as unknown as { webkitAudioContext: typeof AudioContext }).webkitAudioContext;
    if (!AudioCtx) return;
    if (!sharedAudioCtx || sharedAudioCtx.state === "closed") {
      sharedAudioCtx = new AudioCtx();
    }
    const ctx = sharedAudioCtx;
    if (ctx.state === "suspended") {
      void ctx.resume().catch(() => {});
    }
    const osc = ctx.createOscillator();
    const gain = ctx.createGain();
    osc.type = "sine";
    osc.frequency.setValueAtTime(528, ctx.currentTime);
    gain.gain.setValueAtTime(0.0001, ctx.currentTime);
    gain.gain.exponentialRampToValueAtTime(0.12, ctx.currentTime + 0.04);
    gain.gain.exponentialRampToValueAtTime(0.0001, ctx.currentTime + 1.1);
    osc.connect(gain);
    gain.connect(ctx.destination);
    osc.onended = () => {
      osc.disconnect();
      gain.disconnect();
    };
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
  const [completedProjects, setCompletedProjects] = useState<Project[]>([]);
  const [showCompleted, setShowCompleted] = useState(false);
  const [undo, setUndo] = useState<{ message: string; run: () => Promise<unknown> } | null>(null);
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
  const autoFinishFailedIdRef = useRef<string | null>(null);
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
  }, [dark]);

  // Only an explicit choice is persisted; until then the app follows the system theme at launch.
  const toggleTheme = () => {
    localStorage.setItem("tasks-theme", dark ? "light" : "dark");
    setDark(!dark);
  };

  const selectView = useCallback((view: ActiveView) => {
    setActiveView(view);
    setExpandedTaskId(null);
    setShowCompleted(false);
  }, []);

  const runAction = useCallback(async (fn: () => Promise<unknown>): Promise<boolean> => {
    try {
      setErrorMsg(null);
      await fn();
      return true;
    } catch (err) {
      setErrorMsg(String(err));
      return false;
    }
  }, []);

  const offerUndo = useCallback(
    (message: string, run: () => Promise<unknown>) => setUndo({ message, run }),
    [],
  );

  useEffect(() => {
    if (!undo) return;
    const timer = window.setTimeout(() => setUndo(null), 8000);
    return () => window.clearTimeout(timer);
  }, [undo]);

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
        const [list, af] = await Promise.all([api.listHabits(true), focusPromise]);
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
        const viewKey = activeView.kind;
        const param =
          activeView.kind === "area" || activeView.kind === "project"
            ? activeView.id
            : activeView.kind === "tag"
              ? activeView.name
              : activeView.kind === "search"
                ? activeView.query
                : undefined;
        const [list, af, finished] = await Promise.all([
          api.listTasksByView(viewKey, param, showCompleted),
          focusPromise,
          activeView.kind === "logbook" ? api.listCompletedProjects() : Promise.resolve([]),
        ]);
        if (seq !== refreshSeqRef.current) return;
        setTasks(list);
        setCompletedProjects(finished);
        syncActiveFocusFromBackend(af);
      }
    } catch (err) {
      if (seq === refreshSeqRef.current) setErrorMsg(String(err));
    }
  }, [activeView, showCompleted, syncActiveFocusFromBackend]);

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
    async (completed: boolean): Promise<boolean> => {
      if (!activeFocus || finishingFocusRef.current) return false;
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
        const ok = await runAction(async () => {
          await api.finishFocusSession({ id, elapsed_seconds: elapsed, completed });
          autoFinishFailedIdRef.current = null;
          setActiveFocus(null);
          setElapsedSeconds(0);
          if (completed && mode === "pomodoro") {
            setCompletedCycles((c) => c + 1);
            playSoftBellChime();
          }
          await refresh();
        });
        return ok;
      } finally {
        finishingFocusRef.current = false;
      }
    },
    [activeFocus, refresh, runAction],
  );

  // Reset auto-finish error guard when the active focus session changes
  const activeFocusId = activeFocus?.session.id ?? null;
  useEffect(() => {
    autoFinishFailedIdRef.current = null;
  }, [activeFocusId]);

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
      !autoFinishingRef.current &&
      autoFinishFailedIdRef.current !== activeFocus.session.id
    ) {
      const sessionId = activeFocus.session.id;
      autoFinishingRef.current = true;
      void finishActiveFocus(true)
        .then((ok) => {
          if (!ok) autoFinishFailedIdRef.current = sessionId;
        })
        .finally(() => {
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

  const mutate = (fn: () => Promise<unknown>) =>
    runAction(async () => {
      await fn();
      await refresh();
    });

  const handleStartFocus = async (params: {
    mode: FocusMode;
    plannedMinutes?: number;
    taskId?: string | null;
    habitId?: string | null;
  }) => {
    return runAction(async () => {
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
    if (await handleStartFocus({ mode: "pomodoro", taskId })) selectView({ kind: "focus" });
  };

  const handleQuickStartFocusForHabit = async (habitId: string) => {
    if (await handleStartFocus({ mode: "pomodoro", habitId })) selectView({ kind: "focus" });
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
      if (
        !isEditing &&
        !e.metaKey &&
        !e.ctrlKey &&
        !e.altKey &&
        !e.repeat &&
        e.key.toLowerCase() === "n"
      ) {
        e.preventDefault();
        setQuickModalOpen(true);
        return;
      }
      if (e.key === "Escape") setQuickModalOpen(false);
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, []);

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
          onError={setErrorMsg}
          onUndoable={offerUndo}
          onSelectTag={(name) => selectView({ kind: "tag", name })}
          showProjectCrumb={showProjectCrumb}
        />
      ))}
    </div>
  );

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
                    onClick={() => selectView({ kind: "countdowns" })}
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
                onClick={() => selectView({ kind: "habits" })}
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
                        border: `1.4px solid ${isDone ? "var(--accent-bg)" : "var(--hairline-strong)"}`,
                        backgroundColor: isDone ? "var(--accent-bg)" : "transparent",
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

  const renderGenericList = () => {
    const titles: Record<string, string> = {
      inbox: "Inbox",
      upcoming: "Próximos",
      anytime: "Qualquer hora",
      someday: "Algum dia",
      logbook: "Registro",
    };

    const activeArea =
      activeView.kind === "area" ? structure.areas.find((a) => a.id === activeView.id) : undefined;
    let heading = titles[activeView.kind] ?? "";
    let defaultAreaId: string | null = null;
    let defaultScheduleState: "inbox" | "anytime" | "someday" | null = null;

    if (activeView.kind === "area") {
      heading = "Área não encontrada";
      defaultAreaId = activeArea ? activeArea.id : null;
      defaultScheduleState = activeArea ? "anytime" : null;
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
          {activeArea ? (
            <div className="flex items-center gap-3">
              <h1 className="flex-1 min-w-0 flex">
                <EditableName
                  key={activeArea.id}
                  value={activeArea.name}
                  label="Nome da área"
                  className="paper-heading text-[24px] font-semibold w-full"
                  onSave={(name) => mutate(() => api.renameArea(activeArea.id, name))}
                />
              </h1>
              <button
                type="button"
                onClick={async () => {
                  if (!(await mutate(() => api.softDeleteArea(activeArea.id)))) return;
                  selectView({ kind: "today" });
                  offerUndo(`Área "${activeArea.name}" e seus itens movidos para a Lixeira`, () =>
                    api.restoreArea(activeArea.id),
                  );
                }}
                className="inline-flex items-center gap-1 text-xs px-2 py-1 rounded cursor-pointer hover:bg-[var(--p1-soft)]"
                style={{ color: "var(--p1)" }}
              >
                <TrashIcon className="w-3.5 h-3.5" />
                Lixeira
              </button>
            </div>
          ) : (
            <h1 className="paper-heading text-[24px] font-semibold">{heading}</h1>
          )}
        </header>

        {activeView.kind === "logbook" && completedProjects.length > 0 && (
          <section className="mb-6">
            <h2 className="text-xs font-semibold mb-1.5" style={{ color: "var(--ink-muted)" }}>
              Projetos concluídos
            </h2>
            <div className="space-y-1">
              {completedProjects.map((project) => (
                <div
                  key={project.id}
                  className="flex items-center justify-between gap-3 px-3 py-2 rounded-md border"
                  style={{ backgroundColor: "var(--paper-sheet)", borderColor: "var(--hairline)" }}
                >
                  <span className="text-sm min-w-0 truncate">{project.name}</span>
                  <button
                    type="button"
                    aria-label={`Reabrir ${project.name}`}
                    onClick={async () => {
                      if (await mutate(() => api.reopenProject(project.id))) {
                        selectView({ kind: "project", id: project.id });
                      }
                    }}
                    className="text-xs px-2 py-0.5 rounded cursor-pointer hover:bg-[var(--paper-hover)]"
                    style={{ color: "var(--accent)" }}
                  >
                    Reabrir
                  </button>
                </div>
              ))}
            </div>
          </section>
        )}

        {activeView.kind !== "logbook" &&
          activeView.kind !== "search" &&
          !(activeView.kind === "area" && !activeArea) && (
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
              <ProjectCard
                key={proj.id}
                project={proj}
                onOpen={() => selectView({ kind: "project", id: proj.id })}
              />
            ))}
          </div>
        )}

        {tasks.length === 0 && listedProjects.length === 0 && completedProjects.length === 0 ? (
          <p className="py-16 text-center text-sm" style={{ color: "var(--ink-muted)" }}>
            Nenhuma tarefa por aqui.
          </p>
        ) : (
          renderTaskRows(tasks)
        )}
      </div>
    );
  };

  const activeProject =
    activeView.kind === "project"
      ? structure.projects.find((p) => p.id === activeView.id)
      : undefined;

  return (
    <div className="h-full flex overflow-hidden" style={{ backgroundColor: "var(--paper)" }}>
      <Sidebar
        activeView={activeView}
        onSelectView={selectView}
        counts={counts}
        structure={structure}
        dark={dark}
        onToggleTheme={toggleTheme}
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
        ) : activeView.kind === "eisenhower" ? (
          eisenhower ? (
            <EisenhowerView
              matrix={eisenhower}
              structure={structure}
              onChanged={() => void refresh()}
              onError={setErrorMsg}
              onUndoable={offerUndo}
            />
          ) : (
            <p className="max-w-[760px] mx-auto py-12 text-sm" style={{ color: "var(--ink-muted)" }}>
              Carregando...
            </p>
          )
        ) : activeView.kind === "habits" ? (
          <HabitsView
            habits={habits}
            structure={structure}
            onChanged={() => void refresh()}
            onStartFocusForHabit={(hid) => void handleQuickStartFocusForHabit(hid)}
            onError={setErrorMsg}
            onUndoable={offerUndo}
          />
        ) : activeView.kind === "focus" ? (
          focusOverview ? (
            <FocusView
              overview={focusOverview}
              openTasks={openTasksForPicker}
              habits={habits.filter((h) => !h.habit.archived)}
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
          ) : (
            <p className="max-w-[760px] mx-auto py-12 text-sm" style={{ color: "var(--ink-muted)" }}>
              Carregando...
            </p>
          )
        ) : activeView.kind === "countdowns" ? (
          <CountdownsView
            countdowns={countdowns}
            structure={structure}
            tasksWithDeadlines={openTasksForPicker.filter((t) => t.deadline !== null)}
            onChanged={() => void refresh()}
            onError={setErrorMsg}
            onUndoable={offerUndo}
          />
        ) : activeView.kind === "project" ? (
          activeProject ? (
            <ProjectView
              key={activeProject.id}
              project={activeProject}
              structure={structure}
              tasks={tasks}
              todayIso={todayIso}
              showCompleted={showCompleted}
              onToggleCompleted={() => setShowCompleted((v) => !v)}
              renderTaskRows={(list) => renderTaskRows(list, false)}
              onSelectView={selectView}
              onAction={mutate}
              onUndoable={offerUndo}
              onChanged={() => void refresh()}
              onError={setErrorMsg}
            />
          ) : (
            <p className="max-w-[760px] mx-auto py-12 text-sm" style={{ color: "var(--ink-muted)" }}>
              Projeto não encontrado.
            </p>
          )
        ) : activeView.kind === "trash" ? (
          trash ? (
            <TrashView trash={trash} onAction={(fn) => void mutate(fn)} />
          ) : (
            <p className="max-w-[760px] mx-auto py-12 text-sm" style={{ color: "var(--ink-muted)" }}>
              Carregando...
            </p>
          )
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
          onOpenFocusView={() => selectView({ kind: "focus" })}
        />
      )}

      <div
        role="status"
        className="fixed bottom-4 left-[calc(248px+2rem)] z-40 pointer-events-none"
      >
        {undo && (
          <div className="task-sheet rounded-lg px-3.5 py-2 flex items-center gap-3 text-xs pointer-events-auto">
            <span className="max-w-[260px] truncate">{undo.message}</span>
            <button
              type="button"
              onClick={() => {
                setUndo(null);
                void mutate(undo.run);
              }}
              className="font-medium px-2 py-1 rounded cursor-pointer hover:bg-[var(--accent-soft)]"
              style={{ color: "var(--accent)" }}
            >
              Desfazer
            </button>
          </div>
        )}
      </div>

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
