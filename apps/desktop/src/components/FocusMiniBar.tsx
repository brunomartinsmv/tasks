import React from "react";
import { formatTimerClock } from "../api";
import type { FocusSessionView } from "../types";
import { CheckIcon, FocusIcon, PauseIcon, PlayIcon, StopIcon } from "./Icons";

interface FocusMiniBarProps {
  activeSession: FocusSessionView | null;
  breakRemainingSeconds: number | null;
  displaySeconds: number;
  paused: boolean;
  onTogglePause: () => void;
  onComplete: () => void;
  onInterrupt: () => void;
  onStopBreak: () => void;
  onOpenFocusView: () => void;
}

export const FocusMiniBar: React.FC<FocusMiniBarProps> = ({
  activeSession,
  breakRemainingSeconds,
  displaySeconds,
  paused,
  onTogglePause,
  onComplete,
  onInterrupt,
  onStopBreak,
  onOpenFocusView,
}) => {
  if (!activeSession && breakRemainingSeconds === null) return null;

  const isBreak = !activeSession && breakRemainingSeconds !== null;

  return (
    <div
      className="fixed bottom-4 right-5 z-40 task-sheet rounded-lg px-3.5 py-2 flex items-center gap-3"
      style={{ borderColor: "var(--hairline-strong)" }}
    >
      <button
        type="button"
        onClick={onOpenFocusView}
        className="flex items-center gap-2 cursor-pointer text-left"
      >
        <span style={{ color: isBreak ? "var(--p3)" : "var(--accent)" }}>
          <FocusIcon className="w-4 h-4" />
        </span>
        <span className="text-sm font-semibold tabular" style={{ color: "var(--ink)" }}>
          {formatTimerClock(isBreak ? (breakRemainingSeconds ?? 0) : displaySeconds)}
        </span>
        <span
          className="text-xs max-w-[180px] truncate"
          style={{ color: "var(--ink-secondary)" }}
        >
          {isBreak
            ? "Pausa em andamento"
            : activeSession?.target_label ??
              (activeSession?.session.mode === "pomodoro" ? "Pomodoro livre" : "Cronômetro")}
        </span>
      </button>

      {isBreak ? (
        <button
          type="button"
          onClick={onStopBreak}
          className="text-xs px-2 py-1 rounded cursor-pointer hover:bg-[var(--paper-hover)]"
          style={{ color: "var(--ink-secondary)" }}
        >
          Encerrar pausa
        </button>
      ) : (
        <div className="flex items-center gap-1 pl-1 border-l" style={{ borderColor: "var(--hairline)" }}>
          <button
            type="button"
            onClick={onTogglePause}
            title={paused ? "Retomar" : "Pausar"}
            className="p-1.5 rounded cursor-pointer hover:bg-[var(--paper-hover)]"
            style={{ color: "var(--ink-secondary)" }}
          >
            {paused ? <PlayIcon /> : <PauseIcon />}
          </button>
          <button
            type="button"
            onClick={onComplete}
            title="Concluir sessão"
            className="p-1.5 rounded cursor-pointer hover:bg-[var(--accent-soft)]"
            style={{ color: "var(--accent)" }}
          >
            <CheckIcon className="w-3.5 h-3.5" />
          </button>
          <button
            type="button"
            onClick={onInterrupt}
            title="Interromper sessão"
            className="p-1.5 rounded cursor-pointer hover:bg-[var(--p1-soft)]"
            style={{ color: "var(--p1)" }}
          >
            <StopIcon />
          </button>
        </div>
      )}
    </div>
  );
};
