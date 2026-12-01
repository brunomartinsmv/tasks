import React, { useEffect, useState } from "react";
import { api, formatDurationHuman, formatTimerClock } from "../api";
import type {
  FocusMode,
  FocusOverview,
  FocusSessionView,
  FocusSettings,
  HabitWithStats,
  Task,
} from "../types";
import { CheckIcon, PauseIcon, PlayIcon, StopIcon } from "./Icons";

interface FocusViewProps {
  overview: FocusOverview;
  openTasks: Task[];
  habits: HabitWithStats[];
  activeSession: FocusSessionView | null;
  displaySeconds: number;
  elapsedSeconds: number;
  paused: boolean;
  breakRemainingSeconds: number | null;
  breakTotalSeconds: number;
  lastCompletedCycles: number;
  onStart: (params: {
    mode: FocusMode;
    plannedMinutes?: number;
    taskId?: string | null;
    habitId?: string | null;
  }) => void;
  onTogglePause: () => void;
  onComplete: () => void;
  onInterrupt: () => void;
  onStartBreak: (minutes: number) => void;
  onStopBreak: () => void;
  onSettingsSaved: () => void;
  onError?: (msg: string) => void;
}

export const FocusView: React.FC<FocusViewProps> = ({
  overview,
  openTasks,
  habits,
  activeSession,
  displaySeconds,
  elapsedSeconds,
  paused,
  breakRemainingSeconds,
  breakTotalSeconds,
  lastCompletedCycles,
  onStart,
  onTogglePause,
  onComplete,
  onInterrupt,
  onStartBreak,
  onStopBreak,
  onSettingsSaved,
  onError,
}) => {
  const [mode, setMode] = useState<FocusMode>("pomodoro");
  const [targetValue, setTargetValue] = useState<string>("");
  const [targetFilter, setTargetFilter] = useState<string>("");
  const [editingSettings, setEditingSettings] = useState(false);
  const [draftSettings, setDraftSettings] = useState<FocusSettings>(overview.settings);

  useEffect(() => {
    setDraftSettings(overview.settings);
  }, [overview.settings]);

  const isRunning = activeSession !== null;
  const isBreak = !isRunning && breakRemainingSeconds !== null;

  const totalPlanned =
    activeSession?.session.mode === "pomodoro"
      ? (activeSession.session.planned_seconds ?? overview.settings.work_minutes * 60)
      : overview.settings.work_minutes * 60;

  const progressRatio = isBreak
    ? 1 - (breakRemainingSeconds ?? 0) / Math.max(1, breakTotalSeconds)
    : isRunning
      ? activeSession.session.mode === "pomodoro"
        ? Math.min(1, elapsedSeconds / Math.max(1, totalPlanned))
        : (elapsedSeconds % 3600) / 3600
      : 0;

  const radius = 84;
  const circumference = 2 * Math.PI * radius;

  const clockLabel = isBreak
    ? formatTimerClock(breakRemainingSeconds ?? 0)
    : isRunning
      ? formatTimerClock(displaySeconds)
      : mode === "pomodoro"
        ? formatTimerClock(overview.settings.work_minutes * 60)
        : "00:00";

  const handleLaunch = () => {
    let taskId: string | null = null;
    let habitId: string | null = null;
    if (targetValue.startsWith("t:")) taskId = targetValue.slice(2);
    if (targetValue.startsWith("h:")) habitId = targetValue.slice(2);
    onStart({
      mode,
      plannedMinutes: mode === "pomodoro" ? overview.settings.work_minutes : undefined,
      taskId,
      habitId,
    });
  };

  const handleSaveSettings = async (e: React.FormEvent) => {
    e.preventDefault();
    try {
      await api.updateFocusSettings(draftSettings);
      setEditingSettings(false);
      onSettingsSaved();
    } catch (err) {
      onError?.(String(err));
    }
  };

  const suggestLongBreak =
    lastCompletedCycles > 0 &&
    lastCompletedCycles % Math.max(1, overview.settings.cycles_before_long_break) === 0;

  const maxAreaSec = Math.max(1, ...overview.by_area.map((i) => i.seconds));
  const maxProjSec = Math.max(1, ...overview.by_project.map((i) => i.seconds));

  return (
    <div className="max-w-[760px] mx-auto">
      <header className="mb-6 flex items-baseline justify-between">
        <div>
          <h1 className="paper-heading text-[24px] font-semibold">Foco</h1>
          <p className="text-xs mt-0.5" style={{ color: "var(--ink-muted)" }}>
            Pomodoro configurável ou cronômetro livre, vinculado opcionalmente a Tarefas ou Hábitos.
          </p>
        </div>
        <button
          type="button"
          onClick={() => setEditingSettings((v) => !v)}
          className="text-xs px-2.5 py-1 rounded border border-[var(--hairline)] cursor-pointer hover:bg-[var(--paper-hover)]"
          style={{ color: "var(--ink-secondary)" }}
        >
          Ajustar ciclos
        </button>
      </header>

      {editingSettings && (
        <form
          onSubmit={handleSaveSettings}
          className="task-sheet rounded-lg p-4 mb-6 flex flex-wrap items-end gap-4 text-xs"
        >
          <label className="flex flex-col gap-1">
            <span style={{ color: "var(--ink-muted)" }}>Foco (min)</span>
            <input
              type="number"
              min={1}
              max={180}
              value={draftSettings.work_minutes}
              onChange={(e) =>
                setDraftSettings((s) => ({ ...s, work_minutes: Number(e.target.value) || 25 }))
              }
              className="w-20 px-2 py-1 rounded border border-[var(--hairline)] bg-transparent tabular"
            />
          </label>
          <label className="flex flex-col gap-1">
            <span style={{ color: "var(--ink-muted)" }}>Pausa curta</span>
            <input
              type="number"
              min={1}
              max={60}
              value={draftSettings.short_break_minutes}
              onChange={(e) =>
                setDraftSettings((s) => ({
                  ...s,
                  short_break_minutes: Number(e.target.value) || 5,
                }))
              }
              className="w-20 px-2 py-1 rounded border border-[var(--hairline)] bg-transparent tabular"
            />
          </label>
          <label className="flex flex-col gap-1">
            <span style={{ color: "var(--ink-muted)" }}>Pausa longa</span>
            <input
              type="number"
              min={1}
              max={90}
              value={draftSettings.long_break_minutes}
              onChange={(e) =>
                setDraftSettings((s) => ({
                  ...s,
                  long_break_minutes: Number(e.target.value) || 15,
                }))
              }
              className="w-20 px-2 py-1 rounded border border-[var(--hairline)] bg-transparent tabular"
            />
          </label>
          <label className="flex flex-col gap-1">
            <span style={{ color: "var(--ink-muted)" }}>Ciclos até pausa longa</span>
            <input
              type="number"
              min={1}
              max={12}
              value={draftSettings.cycles_before_long_break}
              onChange={(e) =>
                setDraftSettings((s) => ({
                  ...s,
                  cycles_before_long_break: Number(e.target.value) || 4,
                }))
              }
              className="w-20 px-2 py-1 rounded border border-[var(--hairline)] bg-transparent tabular"
            />
          </label>
          <button
            type="submit"
            className="ml-auto px-3 py-1.5 rounded font-medium cursor-pointer"
            style={{ backgroundColor: "var(--accent-bg)", color: "#ffffff" }}
          >
            Salvar
          </button>
        </form>
      )}

      {/* Main Timer Sheet */}
      <section
        className="rounded-xl p-6 mb-7 border flex flex-col items-center"
        style={{
          backgroundColor: "var(--paper-sheet)",
          borderColor: "var(--hairline)",
        }}
      >
        {!isRunning && !isBreak && (
          <div className="w-full flex flex-wrap items-center justify-between gap-3 mb-6">
            <div
              className="inline-flex rounded-md p-0.5 border text-xs"
              style={{ borderColor: "var(--hairline)", backgroundColor: "var(--paper)" }}
            >
              <button
                type="button"
                onClick={() => setMode("pomodoro")}
                className="px-3 py-1 rounded cursor-pointer"
                style={{
                  backgroundColor: mode === "pomodoro" ? "var(--paper-sheet)" : "transparent",
                  color: mode === "pomodoro" ? "var(--ink)" : "var(--ink-muted)",
                  fontWeight: mode === "pomodoro" ? 500 : 400,
                }}
              >
                Pomodoro ({overview.settings.work_minutes}m)
              </button>
              <button
                type="button"
                onClick={() => setMode("stopwatch")}
                className="px-3 py-1 rounded cursor-pointer"
                style={{
                  backgroundColor: mode === "stopwatch" ? "var(--paper-sheet)" : "transparent",
                  color: mode === "stopwatch" ? "var(--ink)" : "var(--ink-muted)",
                  fontWeight: mode === "stopwatch" ? 500 : 400,
                }}
              >
                Cronômetro
              </button>
            </div>

            <div className="flex items-center gap-2 flex-wrap">
              {openTasks.length > 15 && (
                <input
                  type="search"
                  value={targetFilter}
                  onChange={(e) => setTargetFilter(e.target.value)}
                  placeholder="Filtrar tarefa..."
                  aria-label="Filtrar tarefa para sessão de foco"
                  className="text-xs rounded-md px-2 py-1.5 border border-[var(--hairline)] bg-transparent w-36"
                />
              )}
              <select
                value={targetValue}
                onChange={(e) => setTargetValue(e.target.value)}
                className="text-xs rounded-md px-2.5 py-1.5 border border-[var(--hairline)] bg-transparent max-w-[300px]"
              >
                <option value="">Sessão livre (sem vínculo)</option>
                {openTasks.length > 0 && (
                  <optgroup label="Tarefas abertas">
                    {openTasks
                      .filter(
                        (t) =>
                          !targetFilter.trim() ||
                          t.title.toLowerCase().includes(targetFilter.trim().toLowerCase()) ||
                          targetValue === `t:${t.id}`,
                      )
                      .map((t) => (
                        <option key={t.id} value={`t:${t.id}`}>
                          {t.title}
                        </option>
                      ))}
                  </optgroup>
                )}
                {habits.length > 0 && (
                  <optgroup label="Hábitos">
                    {habits.map((h) => (
                      <option key={h.habit.id} value={`h:${h.habit.id}`}>
                        {h.habit.name}
                      </option>
                    ))}
                  </optgroup>
                )}
              </select>
            </div>
          </div>
        )}

        {/* Classic dial */}
        <div className="relative w-[200px] h-[200px] flex items-center justify-center my-2">
          <svg width="200" height="200" viewBox="0 0 200 200" className="absolute inset-0">
            <circle
              cx="100"
              cy="100"
              r={radius}
              fill="none"
              stroke="var(--hairline)"
              strokeWidth="3"
            />
            <circle
              cx="100"
              cy="100"
              r={radius}
              fill="none"
              stroke={isBreak ? "var(--p3)" : "var(--accent)"}
              strokeWidth="3.5"
              strokeDasharray={circumference}
              strokeDashoffset={circumference * (1 - Math.max(0, Math.min(1, progressRatio)))}
              transform="rotate(-90 100 100)"
              strokeLinecap="round"
              style={{ transition: "stroke-dashoffset 400ms linear" }}
            />
          </svg>
          <div className="text-center z-10 px-4">
            <div className="text-[36px] font-semibold tracking-[-0.03em] tabular leading-none">
              {clockLabel}
            </div>
            <div
              className="text-xs mt-2 max-w-[150px] truncate"
              style={{ color: "var(--ink-muted)" }}
            >
              {isBreak
                ? "Pausa"
                : isRunning
                  ? activeSession.target_label ??
                    (activeSession.session.mode === "pomodoro" ? "Pomodoro" : "Cronômetro")
                  : "Pronto para iniciar"}
            </div>
          </div>
        </div>

        {/* Actions */}
        <div className="mt-5 flex items-center gap-2.5">
          {!isRunning && !isBreak && (
            <>
              <button
                type="button"
                onClick={handleLaunch}
                className="inline-flex items-center gap-2 px-5 py-2 rounded-md text-sm font-medium cursor-pointer"
                style={{ backgroundColor: "var(--accent-bg)", color: "#ffffff" }}
              >
                <PlayIcon />
                Iniciar foco
              </button>

              <button
                type="button"
                onClick={() =>
                  onStartBreak(
                    suggestLongBreak
                      ? overview.settings.long_break_minutes
                      : overview.settings.short_break_minutes,
                  )
                }
                className="px-3 py-2 rounded-md text-xs border border-[var(--hairline)] cursor-pointer hover:bg-[var(--paper-hover)]"
                style={{ color: "var(--ink-secondary)" }}
              >
                {suggestLongBreak
                  ? `Pausa longa (${overview.settings.long_break_minutes}m)`
                  : `Pausa curta (${overview.settings.short_break_minutes}m)`}
              </button>
            </>
          )}

          {isRunning && (
            <>
              <button
                type="button"
                onClick={onTogglePause}
                className="inline-flex items-center gap-1.5 px-4 py-2 rounded-md text-xs font-medium border border-[var(--hairline-strong)] cursor-pointer hover:bg-[var(--paper-hover)]"
              >
                {paused ? <PlayIcon /> : <PauseIcon />}
                {paused ? "Retomar" : "Pausar"}
              </button>
              <button
                type="button"
                onClick={onComplete}
                className="inline-flex items-center gap-1.5 px-4 py-2 rounded-md text-xs font-medium cursor-pointer"
                style={{ backgroundColor: "var(--accent-bg)", color: "#ffffff" }}
              >
                <CheckIcon />
                Concluir
              </button>
              <button
                type="button"
                onClick={onInterrupt}
                className="inline-flex items-center gap-1.5 px-3 py-2 rounded-md text-xs cursor-pointer hover:bg-[var(--p1-soft)]"
                style={{ color: "var(--p1)" }}
              >
                <StopIcon />
                Interromper
              </button>
            </>
          )}

          {isBreak && (
            <button
              type="button"
              onClick={onStopBreak}
              className="px-4 py-2 rounded-md text-xs font-medium border border-[var(--hairline-strong)] cursor-pointer hover:bg-[var(--paper-hover)]"
            >
              Encerrar pausa
            </button>
          )}
        </div>
      </section>

      {/* Quiet statistics */}
      <section className="grid grid-cols-3 gap-3 mb-6">
        <div
          className="rounded-lg p-3.5 border"
          style={{ backgroundColor: "var(--paper-sheet)", borderColor: "var(--hairline)" }}
        >
          <div className="text-xs" style={{ color: "var(--ink-muted)" }}>
            Focado hoje
          </div>
          <div className="text-lg font-semibold tabular mt-1">
            {formatDurationHuman(overview.today_seconds)}
          </div>
        </div>
        <div
          className="rounded-lg p-3.5 border"
          style={{ backgroundColor: "var(--paper-sheet)", borderColor: "var(--hairline)" }}
        >
          <div className="text-xs" style={{ color: "var(--ink-muted)" }}>
            Sessões hoje
          </div>
          <div className="text-lg font-semibold tabular mt-1">
            {overview.today_completed_sessions}
          </div>
        </div>
        <div
          className="rounded-lg p-3.5 border"
          style={{ backgroundColor: "var(--paper-sheet)", borderColor: "var(--hairline)" }}
        >
          <div className="text-xs" style={{ color: "var(--ink-muted)" }}>
            Últimos 7 dias
          </div>
          <div className="text-lg font-semibold tabular mt-1">
            {formatDurationHuman(overview.week_seconds)}
          </div>
        </div>
      </section>

      {(overview.by_project.length > 0 || overview.by_area.length > 0) && (
        <div className="grid grid-cols-1 sm:grid-cols-2 gap-4 mb-6">
          {overview.by_project.length > 0 && (
            <div
              className="rounded-lg p-4 border"
              style={{ backgroundColor: "var(--paper-sheet)", borderColor: "var(--hairline)" }}
            >
              <h2 className="text-xs font-semibold mb-3" style={{ color: "var(--ink-secondary)" }}>
                Tempo por Projeto (7 dias)
              </h2>
              <div className="space-y-2.5">
                {overview.by_project.map((item) => (
                  <div key={item.name} className="text-xs">
                    <div className="flex justify-between mb-1">
                      <span className="truncate">{item.name}</span>
                      <span className="tabular" style={{ color: "var(--ink-muted)" }}>
                        {formatDurationHuman(item.seconds)}
                      </span>
                    </div>
                    <div
                      className="h-1 rounded-full overflow-hidden"
                      style={{ backgroundColor: "var(--p4-soft)" }}
                    >
                      <div
                        className="h-full rounded-full"
                        style={{
                          width: `${Math.round((item.seconds / maxProjSec) * 100)}%`,
                          backgroundColor: "var(--accent)",
                        }}
                      />
                    </div>
                  </div>
                ))}
              </div>
            </div>
          )}

          {overview.by_area.length > 0 && (
            <div
              className="rounded-lg p-4 border"
              style={{ backgroundColor: "var(--paper-sheet)", borderColor: "var(--hairline)" }}
            >
              <h2 className="text-xs font-semibold mb-3" style={{ color: "var(--ink-secondary)" }}>
                Tempo por Área (7 dias)
              </h2>
              <div className="space-y-2.5">
                {overview.by_area.map((item) => (
                  <div key={item.name} className="text-xs">
                    <div className="flex justify-between mb-1">
                      <span className="truncate">{item.name}</span>
                      <span className="tabular" style={{ color: "var(--ink-muted)" }}>
                        {formatDurationHuman(item.seconds)}
                      </span>
                    </div>
                    <div
                      className="h-1 rounded-full overflow-hidden"
                      style={{ backgroundColor: "var(--p4-soft)" }}
                    >
                      <div
                        className="h-full rounded-full"
                        style={{
                          width: `${Math.round((item.seconds / maxAreaSec) * 100)}%`,
                          backgroundColor: "var(--ink-secondary)",
                        }}
                      />
                    </div>
                  </div>
                ))}
              </div>
            </div>
          )}
        </div>
      )}

      {overview.recent_sessions.length > 0 && (
        <section>
          <h2 className="text-xs font-semibold mb-2 px-1" style={{ color: "var(--ink-muted)" }}>
            Sessões recentes
          </h2>
          <div className="divide-y divide-[var(--hairline)] border-t border-b border-[var(--hairline)]">
            {overview.recent_sessions.slice(0, 10).map((item) => (
              <div
                key={item.session.id}
                className="flex items-center justify-between py-2 px-1 text-xs"
              >
                <div className="min-w-0">
                  <span className="font-medium" style={{ color: "var(--ink)" }}>
                    {item.target_label ??
                      (item.session.mode === "pomodoro" ? "Pomodoro livre" : "Cronômetro livre")}
                  </span>
                  {item.project_name && (
                    <span className="ml-2" style={{ color: "var(--ink-muted)" }}>
                      {item.project_name}
                    </span>
                  )}
                </div>
                <div className="flex items-center gap-3 tabular shrink-0">
                  <span
                    style={{
                      color:
                        item.session.status === "completed" ? "var(--accent)" : "var(--ink-muted)",
                    }}
                  >
                    {item.session.status === "completed" ? "Concluída" : "Interrompida"}
                  </span>
                  <span style={{ color: "var(--ink-secondary)" }}>
                    {formatDurationHuman(item.session.elapsed_seconds)}
                  </span>
                </div>
              </div>
            ))}
          </div>
        </section>
      )}
    </div>
  );
};
