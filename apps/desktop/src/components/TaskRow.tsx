import React, { useCallback, useEffect, useState } from "react";
import { api, formatShortDate, formatTimeBlock, localTodayIso } from "../api";
import { describeRecurrence, recurrenceOptions } from "../recurrence";
import type { Priority, ScheduleState, StructureSummary, Task, UpdateTaskInput } from "../types";
import {
  CheckIcon,
  ClockIcon,
  FlagIcon,
  FocusIcon,
  PlusIcon,
  RepeatIcon,
  TrashIcon,
} from "./Icons";

interface TaskRowProps {
  task: Task;
  structure: StructureSummary;
  expanded: boolean;
  onToggleExpand: () => void;
  onChanged: () => void;
  onStartFocus?: (taskId: string) => void;
  onError?: (msg: string) => void;
  onUndoable: (message: string, undo: () => Promise<unknown>) => void;
  onSelectTag: (name: string) => void;
  showProjectCrumb?: boolean;
}

const priorityColor: Record<Priority, string> = {
  p1: "var(--p1)",
  p2: "var(--p2)",
  p3: "var(--p3)",
  p4: "var(--p4)",
};

const priorityLabel: Record<Priority, string> = {
  p1: "P1 Fazer agora",
  p2: "P2 Agendar",
  p3: "P3 Resolver rápido",
  p4: "P4 Depois",
};

/** Presets plus the current duration, which natural language can set to any value (e.g. 75m). */
const durationOptions = (current: number) =>
  [...new Set([15, 30, 45, 60, 90, 120, 180, current])].sort((a, b) => a - b);

export const TaskRow: React.FC<TaskRowProps> = ({
  task,
  structure,
  expanded,
  onToggleExpand,
  onChanged,
  onStartFocus,
  onError,
  onUndoable,
  onSelectTag,
  showProjectCrumb = true,
}) => {
  const todayIso = localTodayIso();
  const [title, setTitle] = useState(task.title);
  const [notes, setNotes] = useState(task.notes);
  const [newStep, setNewStep] = useState("");
  const [newTag, setNewTag] = useState("");
  const [toggling, setToggling] = useState(false);

  useEffect(() => {
    setTitle(task.title);
    setNotes(task.notes);
  }, [task.id, task.title, task.notes]);

  const project = task.project_id
    ? structure.projects.find((p) => p.id === task.project_id) ?? null
    : null;
  const parentProject = project?.parent_project_id
    ? structure.projects.find((p) => p.id === project.parent_project_id) ?? null
    : null;
  const sectionsForProject = task.project_id
    ? structure.sections.filter((s) => s.project_id === task.project_id)
    : [];

  const patch = useCallback(
    async (input: UpdateTaskInput) => {
      try {
        await api.updateTask(task.id, input);
        onChanged();
      } catch (err) {
        onError?.(String(err));
      }
    },
    [task.id, onChanged, onError],
  );

  const flushPendingEdits = useCallback(async () => {
    const trimmed = title.trim();
    const updates: UpdateTaskInput = {};
    if (trimmed && trimmed !== task.title) updates.title = trimmed;
    if (notes !== task.notes) updates.notes = notes;
    if (Object.keys(updates).length > 0) {
      await patch(updates);
    }
  }, [title, notes, task.title, task.notes, patch]);

  const handleClose = async () => {
    await flushPendingEdits();
    onToggleExpand();
  };

  const handleToggleComplete = async (e: React.MouseEvent) => {
    e.stopPropagation();
    if (toggling) return;
    setToggling(true);
    try {
      if (task.status === "completed") {
        await api.reopenTask(task.id);
      } else {
        await api.completeTask(task.id);
        onUndoable(`"${task.title}" concluída`, () => api.reopenTask(task.id));
      }
      onChanged();
    } catch (err) {
      onError?.(String(err));
    } finally {
      setToggling(false);
    }
  };

  const handleAddChecklist = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!newStep.trim()) return;
    try {
      await api.addChecklistItem(task.id, newStep.trim());
      setNewStep("");
      onChanged();
    } catch (err) {
      onError?.(String(err));
    }
  };

  const handleAddTag = async (e: React.FormEvent) => {
    e.preventDefault();
    const clean = newTag.trim().replace(/^@/, "");
    if (!clean) return;
    const next = Array.from(new Set([...task.tags.map((t) => t.name), clean]));
    setNewTag("");
    await patch({ tag_names: next });
  };

  const handleRemoveTag = async (tagName: string) => {
    const next = task.tags.map((t) => t.name).filter((n) => n !== tagName);
    await patch({ tag_names: next });
  };

  const checklistDone = task.checklist.filter((c) => c.completed).length;
  const deadlineUrgent = task.deadline !== null && task.deadline <= todayIso;
  const isCompleted = task.status === "completed";

  if (!expanded) {
    return (
      <div className="group flex items-start gap-3 px-2.5 py-2 rounded-md transition-colors hover:bg-[var(--paper-hover)]">
        <button
          type="button"
          disabled={toggling}
          onClick={(e) => void handleToggleComplete(e)}
          aria-label={isCompleted ? `Reabrir ${task.title}` : `Concluir ${task.title}`}
          className="mt-0.5 w-[17px] h-[17px] rounded-full flex items-center justify-center shrink-0 cursor-pointer transition-colors"
          style={{
            border: `1.5px solid ${isCompleted ? "var(--accent-bg)" : priorityColor[task.priority]}`,
            backgroundColor: isCompleted ? "var(--accent-bg)" : "transparent",
            color: "#ffffff",
          }}
        >
          {isCompleted && <CheckIcon className="w-2.5 h-2.5" />}
        </button>

        <button
          type="button"
          onClick={onToggleExpand}
          aria-expanded={false}
          aria-label={`Abrir detalhes de ${task.title}`}
          className="flex-1 min-w-0 flex items-start justify-between gap-3 text-left cursor-pointer bg-transparent border-0 p-0"
        >
          <div className="flex-1 min-w-0">
            <div className="flex items-baseline gap-2 flex-wrap">
              <span
                className={isCompleted ? "line-through opacity-55" : ""}
                style={{ color: "var(--ink)" }}
              >
                {task.title}
              </span>

              {task.tags.map((tag) => (
                <span
                  key={tag.id}
                  className="text-[11px] px-1.5 py-0.5 rounded"
                  style={{ backgroundColor: "var(--p4-soft)", color: "var(--ink-secondary)" }}
                >
                  @{tag.name}
                </span>
              ))}
            </div>

            {(showProjectCrumb && project) || task.checklist.length > 0 ? (
              <div
                className="flex items-center gap-3 mt-0.5 text-xs"
                style={{ color: "var(--ink-muted)" }}
              >
                {showProjectCrumb && project && (
                  <span>
                    {parentProject ? `${parentProject.name} / ${project.name}` : project.name}
                  </span>
                )}
                {task.checklist.length > 0 && (
                  <span className="tabular">
                    {checklistDone}/{task.checklist.length} passos
                  </span>
                )}
              </div>
            ) : null}
          </div>

          <div className="flex items-center gap-2.5 shrink-0 text-xs tabular mt-0.5">
            {task.recurrence && (
              <span style={{ color: "var(--ink-muted)" }} title={describeRecurrence(task.recurrence)}>
                <RepeatIcon />
              </span>
            )}

            {task.time_block && (
              <span className="inline-flex items-center gap-1" style={{ color: "var(--accent)" }}>
                <ClockIcon />
                {formatTimeBlock(task.time_block.start_minute, task.time_block.duration_minutes)}
              </span>
            )}

            {task.planned_date && (
              <span
                style={{
                  color: task.planned_date < todayIso ? "var(--p1)" : "var(--ink-secondary)",
                }}
              >
                {formatShortDate(task.planned_date, todayIso)}
              </span>
            )}

            {task.deadline && (
              <span
                className="inline-flex items-center gap-1"
                style={{ color: deadlineUrgent ? "var(--p1)" : "var(--p3)" }}
                title="Prazo externo"
              >
                <FlagIcon />
                {formatShortDate(task.deadline, todayIso)}
              </span>
            )}
          </div>
        </button>
      </div>
    );
  }

  const repeatOptions = recurrenceOptions(task.planned_date ?? todayIso, task.recurrence);

  const startTimeVal = task.time_block
    ? `${String(Math.floor(task.time_block.start_minute / 60)).padStart(2, "0")}:${String(
        task.time_block.start_minute % 60,
      ).padStart(2, "0")}`
    : "";

  const handleTimeChange = async (hhmm: string, duration: number) => {
    if (!hhmm) {
      await patch({ time_block: null });
      return;
    }
    const [h, m] = hhmm.split(":").map(Number);
    if (Number.isNaN(h) || Number.isNaN(m)) return;
    await patch({
      schedule_state: "scheduled",
      planned_date: task.planned_date ?? todayIso,
      time_block: { start_minute: h * 60 + m, duration_minutes: Math.max(5, duration) },
    });
  };

  return (
    <div
      className="task-sheet rounded-lg my-2 p-4"
      onKeyDown={(e) => {
        if (e.key === "Escape") {
          e.stopPropagation();
          void handleClose();
        }
      }}
    >
      <div className="flex items-start gap-3">
        <button
          type="button"
          disabled={toggling}
          onClick={(e) => void handleToggleComplete(e)}
          aria-label={isCompleted ? "Reabrir tarefa" : "Concluir tarefa"}
          className="mt-1 w-[18px] h-[18px] rounded-full flex items-center justify-center shrink-0 cursor-pointer"
          style={{
            border: `1.5px solid ${isCompleted ? "var(--accent-bg)" : priorityColor[task.priority]}`,
            backgroundColor: isCompleted ? "var(--accent-bg)" : "transparent",
            color: "#ffffff",
          }}
        >
          {isCompleted && <CheckIcon className="w-2.5 h-2.5" />}
        </button>

        <div className="flex-1 min-w-0">
          <input
            type="text"
            value={title}
            aria-label="Título da tarefa"
            onChange={(e) => setTitle(e.target.value)}
            onBlur={() => void flushPendingEdits()}
            onKeyDown={(e) => {
              if (e.key === "Enter") e.currentTarget.blur();
            }}
            className="w-full text-[15px] font-medium bg-transparent outline-none"
            style={{ color: "var(--ink)" }}
          />
          <textarea
            value={notes}
            aria-label="Notas da tarefa"
            onChange={(e) => setNotes(e.target.value)}
            onBlur={() => void flushPendingEdits()}
            placeholder="Notas..."
            rows={notes ? Math.min(6, notes.split("\n").length + 1) : 2}
            className="w-full mt-1.5 text-[13px] bg-transparent outline-none resize-none placeholder:text-[var(--ink-faint)]"
            style={{ color: "var(--ink-secondary)" }}
          />
        </div>

        <button
          type="button"
          onClick={() => void handleClose()}
          className="text-xs px-2 py-1 rounded cursor-pointer hover:bg-[var(--paper-hover)]"
          style={{ color: "var(--ink-muted)" }}
        >
          Fechar
        </button>
      </div>

      {/* Checklist */}
      <div className="mt-3 pl-7">
        {task.checklist.length > 0 && (
          <div className="space-y-1 mb-2">
            {task.checklist.map((item) => (
              <div key={item.id} className="group flex items-center gap-2 text-[13px]">
                <button
                  type="button"
                  aria-label={item.completed ? `Desmarcar ${item.title}` : `Concluir ${item.title}`}
                  onClick={async () => {
                    try {
                      await api.toggleChecklistItem(item.id);
                      onChanged();
                    } catch (err) {
                      onError?.(String(err));
                    }
                  }}
                  className="w-3.5 h-3.5 rounded-sm flex items-center justify-center shrink-0 cursor-pointer"
                  style={{
                    border: `1.25px solid ${item.completed ? "var(--accent-bg)" : "var(--ink-faint)"}`,
                    backgroundColor: item.completed ? "var(--accent-bg)" : "transparent",
                    color: "#ffffff",
                  }}
                >
                  {item.completed && <CheckIcon className="w-2.5 h-2.5" />}
                </button>
                <span
                  className={`flex-1 ${item.completed ? "line-through opacity-55" : ""}`}
                  style={{ color: "var(--ink)" }}
                >
                  {item.title}
                </span>
                <button
                  type="button"
                  aria-label={`Remover passo ${item.title}`}
                  onClick={async () => {
                    try {
                      await api.deleteChecklistItem(item.id);
                      onChanged();
                    } catch (err) {
                      onError?.(String(err));
                    }
                  }}
                  className="opacity-0 group-hover:opacity-100 focus-visible:opacity-100 text-xs px-1 cursor-pointer"
                  style={{ color: "var(--ink-muted)" }}
                >
                  ×
                </button>
              </div>
            ))}
          </div>
        )}

        <form onSubmit={handleAddChecklist} className="flex items-center gap-2">
          <PlusIcon className="w-3.5 h-3.5 text-[var(--ink-muted)]" />
          <input
            type="text"
            value={newStep}
            onChange={(e) => setNewStep(e.target.value)}
            placeholder="Adicionar passo ao checklist..."
            className="flex-1 text-[13px] bg-transparent outline-none placeholder:text-[var(--ink-faint)]"
          />
        </form>
      </div>

      {/* Tags */}
      <div className="mt-3 pl-7 flex flex-wrap items-center gap-1.5">
        {task.tags.map((tag) => (
          <span
            key={tag.id}
            className="inline-flex items-center gap-1 text-xs px-2 py-0.5 rounded"
            style={{ backgroundColor: "var(--p4-soft)", color: "var(--ink-secondary)" }}
          >
            <button
              type="button"
              onClick={() => onSelectTag(tag.name)}
              className="cursor-pointer hover:underline"
            >
              @{tag.name}
            </button>
            <button
              type="button"
              aria-label={`Remover tag ${tag.name}`}
              onClick={() => void handleRemoveTag(tag.name)}
              className="cursor-pointer hover:text-[var(--p1)]"
            >
              ×
            </button>
          </span>
        ))}
        <form onSubmit={handleAddTag} className="inline-flex">
          <input
            type="text"
            value={newTag}
            onChange={(e) => setNewTag(e.target.value)}
            placeholder="+ tag"
            aria-label="Adicionar tag"
            className="w-20 text-xs bg-transparent outline-none placeholder:text-[var(--ink-faint)]"
          />
        </form>
      </div>

      {/* Controls bar */}
      <div
        className="mt-4 pt-3 pl-7 border-t flex flex-wrap items-center gap-x-4 gap-y-2 text-xs"
        style={{ borderColor: "var(--hairline)", color: "var(--ink-secondary)" }}
      >
        <label className="inline-flex items-center gap-1.5">
          <span style={{ color: "var(--ink-muted)" }}>Quando</span>
          <select
            value={task.schedule_state}
            onChange={(e) => {
              const st = e.target.value as ScheduleState;
              if (st === "scheduled") {
                void patch({
                  schedule_state: "scheduled",
                  planned_date: task.planned_date ?? todayIso,
                });
              } else {
                void patch({ schedule_state: st, planned_date: null, time_block: null });
              }
            }}
            className="rounded px-1.5 py-0.5 bg-transparent border border-[var(--hairline)]"
          >
            {((!task.project_id && !task.area_id) || task.schedule_state === "inbox") && (
              <option value="inbox">Inbox</option>
            )}
            <option value="scheduled">Agendada</option>
            <option value="anytime">Qualquer hora</option>
            <option value="someday">Algum dia</option>
          </select>
        </label>

        {task.schedule_state === "scheduled" && (
          <>
            <input
              type="date"
              aria-label="Data planejada"
              value={task.planned_date ?? ""}
              onChange={(e) =>
                void patch({
                  schedule_state: e.target.value ? "scheduled" : "anytime",
                  planned_date: e.target.value || null,
                })
              }
              className="rounded px-1.5 py-0.5 bg-transparent border border-[var(--hairline)] tabular"
            />

            <label className="inline-flex items-center gap-1">
              <ClockIcon className="w-3.5 h-3.5 text-[var(--ink-muted)]" />
              <input
                type="time"
                aria-label="Horário do bloco de tempo"
                value={startTimeVal}
                onChange={(e) =>
                  void handleTimeChange(e.target.value, task.time_block?.duration_minutes ?? 30)
                }
                className="rounded px-1 py-0.5 bg-transparent border border-[var(--hairline)] tabular"
              />
              {task.time_block && (
                <select
                  aria-label="Duração do bloco de tempo"
                  value={task.time_block.duration_minutes}
                  onChange={(e) => void handleTimeChange(startTimeVal, Number(e.target.value))}
                  className="rounded px-1 py-0.5 bg-transparent border border-[var(--hairline)] tabular"
                >
                  {durationOptions(task.time_block.duration_minutes).map((m) => (
                    <option key={m} value={m}>
                      {m}m
                    </option>
                  ))}
                </select>
              )}
            </label>
          </>
        )}

        <label className="inline-flex items-center gap-1.5">
          <RepeatIcon className="w-3.5 h-3.5 text-[var(--ink-muted)]" />
          <span style={{ color: "var(--ink-muted)" }}>Repetir</span>
          <select
            value={task.recurrence ? describeRecurrence(task.recurrence) : ""}
            onChange={(e) =>
              void patch({
                recurrence: repeatOptions.find((r) => describeRecurrence(r) === e.target.value) ?? null,
              })
            }
            className="rounded px-1.5 py-0.5 bg-transparent border border-[var(--hairline)]"
          >
            <option value="">Nunca</option>
            {repeatOptions.map((rule) => (
              <option key={describeRecurrence(rule)} value={describeRecurrence(rule)}>
                {describeRecurrence(rule)}
              </option>
            ))}
          </select>
        </label>

        <label className="inline-flex items-center gap-1.5">
          <FlagIcon className="w-3.5 h-3.5 text-[var(--ink-muted)]" />
          <span style={{ color: "var(--ink-muted)" }}>Prazo</span>
          <input
            type="date"
            value={task.deadline ?? ""}
            onChange={(e) => void patch({ deadline: e.target.value || null })}
            className="rounded px-1.5 py-0.5 bg-transparent border border-[var(--hairline)] tabular"
          />
        </label>

        <label className="inline-flex items-center gap-1.5">
          <span style={{ color: "var(--ink-muted)" }}>Prioridade</span>
          <select
            value={task.priority}
            onChange={(e) => void patch({ priority: e.target.value as Priority })}
            className="rounded px-1.5 py-0.5 bg-transparent border border-[var(--hairline)]"
          >
            {(["p1", "p2", "p3", "p4"] as Priority[]).map((p) => (
              <option key={p} value={p}>
                {priorityLabel[p]}
              </option>
            ))}
          </select>
        </label>

        <label className="inline-flex items-center gap-1.5">
          <span style={{ color: "var(--ink-muted)" }}>Local</span>
          <select
            value={task.project_id ? `p:${task.project_id}` : task.area_id ? `a:${task.area_id}` : ""}
            onChange={(e) => {
              const v = e.target.value;
              if (!v) {
                void patch({ project_id: null, area_id: null, section_id: null });
              } else if (v.startsWith("p:")) {
                void patch({ project_id: v.slice(2), area_id: null });
              } else if (v.startsWith("a:")) {
                void patch({ area_id: v.slice(2), project_id: null, section_id: null });
              }
            }}
            className="rounded px-1.5 py-0.5 bg-transparent border border-[var(--hairline)] max-w-[180px]"
          >
            <option value="">Sem projeto</option>
            {structure.areas.length > 0 && (
              <optgroup label="Áreas">
                {structure.areas.map((a) => (
                  <option key={a.id} value={`a:${a.id}`}>
                    {a.name}
                  </option>
                ))}
              </optgroup>
            )}
            {structure.projects.length > 0 && (
              <optgroup label="Projetos">
                {structure.projects.map((p) => {
                  const parent = p.parent_project_id
                    ? structure.projects.find((x) => x.id === p.parent_project_id)
                    : null;
                  return (
                    <option key={p.id} value={`p:${p.id}`}>
                      {parent ? `${parent.name} / ${p.name}` : p.name}
                    </option>
                  );
                })}
              </optgroup>
            )}
          </select>
        </label>

        {sectionsForProject.length > 0 && (
          <label className="inline-flex items-center gap-1.5">
            <span style={{ color: "var(--ink-muted)" }}>Seção</span>
            <select
              value={task.section_id ?? ""}
              onChange={(e) => void patch({ section_id: e.target.value || null })}
              className="rounded px-1.5 py-0.5 bg-transparent border border-[var(--hairline)]"
            >
              <option value="">Nenhuma</option>
              {sectionsForProject.map((s) => (
                <option key={s.id} value={s.id}>
                  {s.name}
                </option>
              ))}
            </select>
          </label>
        )}

        <div className="ml-auto flex items-center gap-2">
          {onStartFocus && !isCompleted && (
            <button
              type="button"
              onClick={() => onStartFocus(task.id)}
              className="inline-flex items-center gap-1 px-2 py-1 rounded cursor-pointer hover:bg-[var(--accent-soft)]"
              style={{ color: "var(--accent)" }}
            >
              <FocusIcon className="w-3.5 h-3.5" />
              Focar
            </button>
          )}
          <button
            type="button"
            onClick={async () => {
              try {
                await api.softDeleteTask(task.id);
                onUndoable(`"${task.title}" movida para a Lixeira`, () => api.restoreTask(task.id));
                onToggleExpand();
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
    </div>
  );
};
