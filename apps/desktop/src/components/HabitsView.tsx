import React, { useState } from "react";
import { api, localTodayIso } from "../api";
import type {
  Habit,
  HabitFrequency,
  HabitGoal,
  HabitWithStats,
  StructureSummary,
} from "../types";
import { CheckIcon, FocusIcon, PlusIcon, TrashIcon } from "./Icons";

interface HabitsViewProps {
  habits: HabitWithStats[];
  structure: StructureSummary;
  onChanged: () => void;
  onStartFocusForHabit: (habitId: string) => void;
  onError?: (msg: string) => void;
  onUndoable: (message: string, undo: () => Promise<unknown>) => void;
}

const WEEKDAYS = [
  { id: 1, short: "S", label: "Seg" },
  { id: 2, short: "T", label: "Ter" },
  { id: 3, short: "Q", label: "Qua" },
  { id: 4, short: "Q", label: "Qui" },
  { id: 5, short: "S", label: "Sex" },
  { id: 6, short: "S", label: "Sáb" },
  { id: 7, short: "D", label: "Dom" },
];

function frequencySummary(freq: HabitFrequency): string {
  if (freq.kind === "daily") return "Todos os dias";
  if (freq.kind === "times_per_week") return `${freq.target}x por semana`;
  const names = freq.weekdays
    .map((d) => WEEKDAYS.find((w) => w.id === d)?.label ?? "")
    .filter(Boolean);
  return names.join(", ");
}

export const HabitsView: React.FC<HabitsViewProps> = ({
  habits,
  structure,
  onChanged,
  onStartFocusForHabit,
  onError,
  onUndoable,
}) => {
  const [formOpen, setFormOpen] = useState(false);
  const [editingId, setEditingId] = useState<string | null>(null);
  const [name, setName] = useState("");
  const [areaId, setAreaId] = useState("");
  const [freqKind, setFreqKind] = useState<"daily" | "weekdays" | "times_per_week">("daily");
  const [weekdays, setWeekdays] = useState<number[]>([1, 2, 3, 4, 5]);
  const [timesPerWeek, setTimesPerWeek] = useState(4);
  const [goalKind, setGoalKind] = useState<"binary" | "quantitative">("binary");
  const [targetValue, setTargetValue] = useState("30");
  const [unit, setUnit] = useState("min");
  const [expandedId, setExpandedId] = useState<string | null>(null);
  const [customInputs, setCustomInputs] = useState<Record<string, string>>({});

  const todayIso = localTodayIso();
  const activeHabits = habits.filter((h) => !h.habit.archived);
  const archivedHabits = habits.filter((h) => h.habit.archived);

  const openForm = (habit: Habit | null) => {
    const freq = habit?.frequency ?? { kind: "daily" };
    const goal = habit?.goal ?? { kind: "binary" };
    setEditingId(habit?.id ?? null);
    setName(habit?.name ?? "");
    setAreaId(habit?.area_id ?? "");
    setFreqKind(freq.kind);
    setWeekdays(freq.kind === "weekdays" ? freq.weekdays : [1, 2, 3, 4, 5]);
    setTimesPerWeek(freq.kind === "times_per_week" ? freq.target : 4);
    setGoalKind(goal.kind);
    setTargetValue(goal.kind === "quantitative" ? String(goal.target) : "30");
    setUnit(goal.kind === "quantitative" ? goal.unit : "min");
    setFormOpen(true);
  };

  const setArchived = async (habit: Habit, archived: boolean) => {
    try {
      await api.updateHabit(habit.id, { archived });
      if (archived) {
        onUndoable(`"${habit.name}" arquivado`, () => api.updateHabit(habit.id, { archived: false }));
      }
      onChanged();
    } catch (err) {
      onError?.(String(err));
    }
  };

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!name.trim()) return;
    const frequency: HabitFrequency =
      freqKind === "daily"
        ? { kind: "daily" }
        : freqKind === "weekdays"
          ? { kind: "weekdays", weekdays: weekdays.length ? weekdays : [1, 3, 5] }
          : { kind: "times_per_week", target: timesPerWeek };

    const goal: HabitGoal =
      goalKind === "binary"
        ? { kind: "binary" }
        : {
            kind: "quantitative",
            target: Math.max(0.1, Number(targetValue) || 1),
            unit: unit.trim() || "un",
          };

    try {
      const input = { name: name.trim(), area_id: areaId || null, frequency, goal };
      await (editingId ? api.updateHabit(editingId, input) : api.createHabit(input));
      setFormOpen(false);
      onChanged();
    } catch (err) {
      onError?.(String(err));
    }
  };

  const toggleBinaryToday = async (item: HabitWithStats, date = todayIso) => {
    const existing =
      date === todayIso
        ? item.today_checkin
        : item.recent_days.find((d) => d.date === date);
    const isDone = existing?.status === "done";
    try {
      if (isDone) {
        await api.clearHabitCheckin(item.habit.id, date);
      } else {
        await api.checkinHabit({
          habit_id: item.habit.id,
          date,
          status: "done",
        });
      }
      onChanged();
    } catch (err) {
      onError?.(String(err));
    }
  };

  const incrementQuant = async (item: HabitWithStats, delta: number) => {
    try {
      await api.checkinHabit({
        habit_id: item.habit.id,
        date: todayIso,
        delta,
      });
      onChanged();
    } catch (err) {
      onError?.(String(err));
    }
  };

  const setQuantValue = async (item: HabitWithStats, raw: string) => {
    const trimmed = raw.trim();
    if (!trimmed) return;
    const val = Number(trimmed.replace(",", "."));
    if (!Number.isFinite(val) || val < 0) return;
    try {
      if (val === 0) {
        await api.clearHabitCheckin(item.habit.id, todayIso);
      } else {
        await api.checkinHabit({
          habit_id: item.habit.id,
          date: todayIso,
          value: val,
        });
      }
      setCustomInputs((prev) => ({ ...prev, [item.habit.id]: "" }));
      onChanged();
    } catch (err) {
      onError?.(String(err));
    }
  };

  return (
    <div className="max-w-[760px] mx-auto">
      <header className="mb-5 flex items-baseline justify-between gap-4">
        <div>
          <h1 className="paper-heading text-[24px] font-semibold">Hábitos</h1>
          <p className="text-xs mt-0.5" style={{ color: "var(--ink-muted)" }}>
            Acompanhamento de consistência e sequência separado da lista de tarefas.
          </p>
        </div>
        <button
          type="button"
          onClick={() => (formOpen ? setFormOpen(false) : openForm(null))}
          className="inline-flex items-center gap-1.5 text-xs font-medium px-3 py-1.5 rounded-md cursor-pointer"
          style={{ backgroundColor: "var(--accent-bg)", color: "#ffffff" }}
        >
          <PlusIcon className="w-3.5 h-3.5" />
          Novo hábito
        </button>
      </header>

      {formOpen && (
        <form key={editingId ?? "new"} onSubmit={handleSubmit} className="task-sheet rounded-lg p-4 mb-6 space-y-3">
          <input
            type="text"
            autoFocus
            value={name}
            onChange={(e) => setName(e.target.value)}
            placeholder="Nome do hábito (ex: Ler 30 min, Beber 2L de água, Treinar)..."
            className="w-full text-[15px] font-medium bg-transparent outline-none pb-2 border-b border-[var(--hairline)]"
          />

          <div className="flex flex-wrap items-center gap-4 text-xs">
            <label className="inline-flex items-center gap-1.5">
              <span style={{ color: "var(--ink-muted)" }}>Frequência</span>
              <select
                value={freqKind}
                onChange={(e) =>
                  setFreqKind(e.target.value as "daily" | "weekdays" | "times_per_week")
                }
                className="rounded px-2 py-1 bg-transparent border border-[var(--hairline)]"
              >
                <option value="daily">Todos os dias</option>
                <option value="weekdays">Dias específicos</option>
                <option value="times_per_week">X vezes por semana</option>
              </select>
            </label>

            {freqKind === "weekdays" && (
              <div className="inline-flex items-center gap-1">
                {WEEKDAYS.map((w) => {
                  const selected = weekdays.includes(w.id);
                  return (
                    <button
                      key={w.id}
                      type="button"
                      onClick={() =>
                        setWeekdays((prev) =>
                          prev.includes(w.id)
                            ? prev.filter((x) => x !== w.id)
                            : [...prev, w.id].sort(),
                        )
                      }
                      title={w.label}
                      className="w-6 h-6 rounded-full text-[11px] font-medium cursor-pointer"
                      style={{
                        backgroundColor: selected ? "var(--accent-bg)" : "var(--p4-soft)",
                        color: selected ? "#ffffff" : "var(--ink-secondary)",
                      }}
                    >
                      {w.short}
                    </button>
                  );
                })}
              </div>
            )}

            {freqKind === "times_per_week" && (
              <label className="inline-flex items-center gap-1.5">
                <input
                  type="number"
                  min={1}
                  max={7}
                  value={timesPerWeek}
                  onChange={(e) => setTimesPerWeek(Math.max(1, Math.min(7, Number(e.target.value) || 1)))}
                  className="w-14 rounded px-2 py-1 bg-transparent border border-[var(--hairline)] tabular"
                />
                <span style={{ color: "var(--ink-muted)" }}>vezes/semana</span>
              </label>
            )}

            {structure.areas.length > 0 && (
              <label className="inline-flex items-center gap-1.5">
                <span style={{ color: "var(--ink-muted)" }}>Área</span>
                <select
                  value={areaId}
                  onChange={(e) => setAreaId(e.target.value)}
                  className="rounded px-2 py-1 bg-transparent border border-[var(--hairline)]"
                >
                  <option value="">Sem área</option>
                  {structure.areas.map((a) => (
                    <option key={a.id} value={a.id}>
                      {a.name}
                    </option>
                  ))}
                </select>
              </label>
            )}
          </div>

          <div className="flex flex-wrap items-center gap-4 text-xs">
            <label className="inline-flex items-center gap-1.5">
              <span style={{ color: "var(--ink-muted)" }}>Meta</span>
              <select
                value={goalKind}
                onChange={(e) => setGoalKind(e.target.value as "binary" | "quantitative")}
                className="rounded px-2 py-1 bg-transparent border border-[var(--hairline)]"
              >
                <option value="binary">Sim / Não</option>
                <option value="quantitative">Quantitativa</option>
              </select>
            </label>

            {goalKind === "quantitative" && (
              <>
                <input
                  type="number"
                  step="any"
                  min="0.1"
                  value={targetValue}
                  onChange={(e) => setTargetValue(e.target.value)}
                  className="w-20 rounded px-2 py-1 bg-transparent border border-[var(--hairline)] tabular"
                />
                <input
                  type="text"
                  value={unit}
                  onChange={(e) => setUnit(e.target.value)}
                  placeholder="min, L, páginas..."
                  className="w-28 rounded px-2 py-1 bg-transparent border border-[var(--hairline)]"
                />
                <span className="text-[11px]" style={{ color: "var(--ink-muted)" }}>
                  Metas em min ou h são atualizadas automaticamente ao concluir uma Sessão de foco.
                </span>
              </>
            )}
          </div>

          <div className="flex justify-end gap-2 pt-2 border-t border-[var(--hairline)] text-xs">
            <button
              type="button"
              onClick={() => setFormOpen(false)}
              className="px-2.5 py-1 rounded cursor-pointer"
              style={{ color: "var(--ink-muted)" }}
            >
              Cancelar
            </button>
            <button
              type="submit"
              className="px-3 py-1 rounded font-medium cursor-pointer"
              style={{ backgroundColor: "var(--accent-bg)", color: "#ffffff" }}
            >
              Salvar hábito
            </button>
          </div>
        </form>
      )}

      {activeHabits.length === 0 ? (
        <div className="py-16 text-center">
          <p className="text-sm" style={{ color: "var(--ink-secondary)" }}>
            Nenhum hábito ativo.
          </p>
          <p className="text-xs mt-1" style={{ color: "var(--ink-muted)" }}>
            Crie hábitos binários (ex: Meditar) ou quantitativos (ex: Ler 30 min, Beber 2 L).
          </p>
        </div>
      ) : (
        <div className="space-y-3">
          {activeHabits.map((item) => {
            const { habit } = item;
            const status = item.today_checkin?.status ?? null;
            const value = item.today_checkin?.value ?? 0;
            const area = habit.area_id
              ? structure.areas.find((a) => a.id === habit.area_id)
              : null;
            const isExpanded = expandedId === habit.id;
            const quantTarget = habit.goal.kind === "quantitative" ? habit.goal.target : 1;
            const quantUnit = habit.goal.kind === "quantitative" ? habit.goal.unit : "";
            const quantPct =
              habit.goal.kind === "quantitative"
                ? Math.min(100, Math.round((value / quantTarget) * 100))
                : status === "done"
                  ? 100
                  : 0;
            const stepDelta = quantTarget >= 10 ? 5 : quantTarget >= 2 ? 0.5 : 1;

            return (
              <article
                key={habit.id}
                className={`rounded-lg p-4 transition-colors ${isExpanded ? "task-sheet" : "border"}`}
                style={
                  isExpanded
                    ? undefined
                    : {
                        backgroundColor: "var(--paper-sheet)",
                        borderColor: "var(--hairline)",
                      }
                }
              >
                <div className="flex items-start gap-3">
                  <button
                    type="button"
                    onClick={() =>
                      habit.goal.kind === "binary"
                        ? void toggleBinaryToday(item)
                        : void incrementQuant(item, stepDelta)
                    }
                    title={
                      habit.goal.kind === "binary"
                        ? "Marcar check-in de hoje"
                        : `Somar +${stepDelta} ${quantUnit}`
                    }
                    className="mt-0.5 w-6 h-6 rounded-full flex items-center justify-center shrink-0 cursor-pointer transition-colors"
                    style={{
                      border: `1.5px solid ${
                        status === "done"
                          ? "var(--accent)"
                          : status === "skipped"
                            ? "var(--p3)"
                            : "var(--hairline-strong)"
                      }`,
                      backgroundColor: status === "done" ? "var(--accent-bg)" : "transparent",
                      color: status === "done" ? "#ffffff" : "var(--ink-secondary)",
                    }}
                  >
                    {status === "done" ? (
                      <CheckIcon className="w-3.5 h-3.5" />
                    ) : habit.goal.kind === "quantitative" ? (
                      <PlusIcon className="w-3.5 h-3.5" />
                    ) : null}
                  </button>

                  <div className="flex-1 min-w-0">
                    <div className="flex items-baseline justify-between gap-2">
                      <button
                        type="button"
                        onClick={() => setExpandedId(isExpanded ? null : habit.id)}
                        className="text-[15px] font-medium text-left cursor-pointer hover:underline"
                        style={{ color: "var(--ink)" }}
                      >
                        {habit.name}
                      </button>

                      <div className="flex items-center gap-3 text-xs tabular shrink-0">
                        <span style={{ color: "var(--ink-secondary)" }}>
                          {item.current_streak}{" "}
                          {habit.frequency.kind === "times_per_week" ? "sem." : "dias"}
                        </span>
                        <span style={{ color: "var(--ink-muted)" }}>
                          {Math.round(item.completion_rate_30d)}% em 30d
                        </span>
                      </div>
                    </div>

                    <div
                      className="flex flex-wrap items-center gap-3 mt-0.5 text-xs"
                      style={{ color: "var(--ink-muted)" }}
                    >
                      <span>{frequencySummary(habit.frequency)}</span>
                      {area && <span>{area.name}</span>}
                      {habit.frequency.kind === "times_per_week" && (
                        <span className="tabular">
                          Semana {item.week_done}/{item.week_target}
                        </span>
                      )}
                      {status === "skipped" && (
                        <span style={{ color: "var(--p3)" }}>Pulado hoje</span>
                      )}
                    </div>

                    {habit.goal.kind === "quantitative" && (
                      <div className="mt-2.5 flex items-center gap-3">
                        <div
                          className="flex-1 h-1.5 rounded-full overflow-hidden"
                          style={{ backgroundColor: "var(--p4-soft)" }}
                        >
                          <div
                            className="h-full rounded-full transition-all"
                            style={{
                              width: `${quantPct}%`,
                              backgroundColor: "var(--accent)",
                            }}
                          />
                        </div>
                        <span
                          className="text-xs tabular shrink-0"
                          style={{ color: "var(--ink-secondary)" }}
                        >
                          {value}/{quantTarget} {quantUnit}
                        </span>
                      </div>
                    )}

                    {/* 14-day paper consistency strip */}
                    <div className="mt-3 flex items-center justify-between gap-2">
                      <div className="flex items-center gap-1.5" title="Últimos 14 dias">
                        {item.recent_days.map((day) => {
                          const isToday = day.date === todayIso;
                          let bg = "transparent";
                          let borderColor = "var(--hairline-strong)";
                          if (day.status === "done") {
                            bg = "var(--accent)";
                            borderColor = "var(--accent)";
                          } else if (day.status === "partial") {
                            bg = "var(--accent-soft)";
                            borderColor = "var(--accent)";
                          } else if (day.status === "skipped") {
                            bg = "var(--p3-soft)";
                            borderColor = "var(--p3)";
                          } else if (!day.scheduled) {
                            borderColor = "var(--hairline)";
                          }
                          return (
                            <button
                              key={day.date}
                              type="button"
                              onClick={() => void toggleBinaryToday(item, day.date)}
                              aria-label={`${habit.name} em ${day.date}: ${day.status ?? (day.scheduled ? "sem check-in" : "folga")}`}
                              title={`${day.date}: ${day.status ?? (day.scheduled ? "sem check-in" : "folga")}`}
                              className="w-3.5 h-3.5 rounded-full cursor-pointer transition-transform hover:scale-110"
                              style={{
                                backgroundColor: bg,
                                border: `${isToday ? "1.8px" : "1.2px"} solid ${borderColor}`,
                              }}
                            />
                          );
                        })}
                      </div>

                      <div className="flex items-center gap-1.5 text-xs">
                        <button
                          type="button"
                          onClick={() => onStartFocusForHabit(habit.id)}
                          className="inline-flex items-center gap-1 px-2 py-0.5 rounded cursor-pointer hover:bg-[var(--accent-soft)]"
                          style={{ color: "var(--accent)" }}
                          title="Iniciar sessão de foco vinculada a este hábito"
                        >
                          <FocusIcon className="w-3.5 h-3.5" />
                          Focar
                        </button>
                        <button
                          type="button"
                          onClick={async () => {
                            try {
                              if (status === "skipped") {
                                await api.clearHabitCheckin(habit.id, todayIso);
                              } else {
                                await api.checkinHabit({
                                  habit_id: habit.id,
                                  date: todayIso,
                                  status: "skipped",
                                });
                              }
                              onChanged();
                            } catch (err) {
                              onError?.(String(err));
                            }
                          }}
                          className="px-2 py-0.5 rounded cursor-pointer hover:bg-[var(--paper-hover)]"
                          style={{ color: "var(--ink-muted)" }}
                        >
                          {status === "skipped" ? "Desfazer pulo" : "Pular hoje"}
                        </button>
                      </div>
                    </div>

                    {isExpanded && (
                      <div
                        className="mt-3 pt-3 border-t flex flex-wrap items-center justify-between gap-3 text-xs"
                        style={{ borderColor: "var(--hairline)" }}
                      >
                        <div className="flex items-center gap-3 tabular" style={{ color: "var(--ink-secondary)" }}>
                          <span>Melhor sequência: {item.best_streak}</span>
                          {habit.goal.kind === "quantitative" && (
                            <form
                              onSubmit={(e) => {
                                e.preventDefault();
                                void setQuantValue(item, customInputs[habit.id] ?? "");
                              }}
                              className="inline-flex items-center gap-1.5"
                            >
                              <input
                                type="number"
                                step="any"
                                min="0"
                                value={customInputs[habit.id] ?? ""}
                                onChange={(e) =>
                                  setCustomInputs((p) => ({ ...p, [habit.id]: e.target.value }))
                                }
                                placeholder={`Definir (${quantUnit})`}
                                className="w-24 px-1.5 py-0.5 rounded border border-[var(--hairline)] bg-transparent tabular"
                              />
                              <button
                                type="submit"
                                className="px-2 py-0.5 rounded cursor-pointer"
                                style={{ backgroundColor: "var(--accent-bg)", color: "#ffffff" }}
                              >
                                Aplicar
                              </button>
                            </form>
                          )}
                        </div>

                        <div className="flex items-center gap-1">
                          <button
                            type="button"
                            onClick={() => openForm(habit)}
                            className="px-2 py-1 rounded cursor-pointer hover:bg-[var(--paper-hover)]"
                            style={{ color: "var(--ink-secondary)" }}
                          >
                            Editar
                          </button>
                          <button
                            type="button"
                            onClick={() => void setArchived(habit, true)}
                            className="px-2 py-1 rounded cursor-pointer hover:bg-[var(--paper-hover)]"
                            style={{ color: "var(--ink-secondary)" }}
                          >
                            Arquivar
                          </button>
                          <button
                            type="button"
                            onClick={async () => {
                              try {
                                await api.softDeleteHabit(habit.id);
                                onUndoable(`"${habit.name}" movido para a Lixeira`, () =>
                                  api.restoreHabit(habit.id),
                                );
                                if (editingId === habit.id) setFormOpen(false);
                                setExpandedId(null);
                                onChanged();
                              } catch (err) {
                                onError?.(String(err));
                              }
                            }}
                            className="inline-flex items-center gap-1 px-2 py-1 rounded cursor-pointer hover:bg-[var(--p1-soft)]"
                            style={{ color: "var(--p1)" }}
                          >
                            <TrashIcon className="w-3.5 h-3.5" />
                            Lixeira
                          </button>
                        </div>
                      </div>
                    )}
                  </div>
                </div>
              </article>
            );
          })}
        </div>
      )}

      {archivedHabits.length > 0 && (
        <details className="mt-6 text-xs">
          <summary className="cursor-pointer" style={{ color: "var(--ink-muted)" }}>
            Arquivados ({archivedHabits.length})
          </summary>
          <div className="mt-2 space-y-1">
            {archivedHabits.map(({ habit }) => (
              <div
                key={habit.id}
                className="flex items-center justify-between gap-3 px-3 py-2 rounded-md border"
                style={{ backgroundColor: "var(--paper-sheet)", borderColor: "var(--hairline)" }}
              >
                <span className="text-sm min-w-0 truncate">{habit.name}</span>
                <button
                  type="button"
                  aria-label={`Reativar ${habit.name}`}
                  onClick={() => void setArchived(habit, false)}
                  className="px-2 py-0.5 rounded cursor-pointer hover:bg-[var(--paper-hover)]"
                  style={{ color: "var(--accent)" }}
                >
                  Reativar
                </button>
              </div>
            ))}
          </div>
        </details>
      )}
    </div>
  );
};
