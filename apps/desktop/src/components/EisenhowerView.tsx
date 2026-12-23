import React, { useState } from "react";
import { api, formatShortDate, localTodayIso } from "../api";
import type { EisenhowerMatrix, Priority, StructureSummary } from "../types";
import { CheckIcon, FlagIcon } from "./Icons";
import { QuickAdd } from "./QuickAdd";

interface EisenhowerViewProps {
  matrix: EisenhowerMatrix;
  structure: StructureSummary;
  onChanged: () => void;
  onError?: (msg: string) => void;
  onUndoable: (message: string, undo: () => Promise<unknown>) => void;
}

interface QuadrantMeta {
  key: keyof EisenhowerMatrix;
  priority: Priority;
  title: string;
  subtitle: string;
  ink: string;
  soft: string;
}

const QUADRANTS: QuadrantMeta[] = [
  {
    key: "q1_do_first",
    priority: "p1",
    title: "Fazer agora",
    subtitle: "Urgente e importante",
    ink: "var(--p1)",
    soft: "var(--p1-soft)",
  },
  {
    key: "q2_schedule",
    priority: "p2",
    title: "Agendar",
    subtitle: "Importante, não urgente",
    ink: "var(--p2)",
    soft: "var(--p2-soft)",
  },
  {
    key: "q3_delegate",
    priority: "p3",
    title: "Resolver rápido",
    subtitle: "Urgente, não importante",
    ink: "var(--p3)",
    soft: "var(--p3-soft)",
  },
  {
    key: "q4_eliminate",
    priority: "p4",
    title: "Depois",
    subtitle: "Nem urgente nem importante",
    ink: "var(--p4)",
    soft: "var(--p4-soft)",
  },
];

export const EisenhowerView: React.FC<EisenhowerViewProps> = ({
  matrix,
  structure,
  onChanged,
  onError,
  onUndoable,
}) => {
  const [dragOver, setDragOver] = useState<Priority | null>(null);
  const [addingIn, setAddingIn] = useState<Priority | null>(null);
  const [busyId, setBusyId] = useState<string | null>(null);
  const todayIso = localTodayIso();

  const movePriority = async (taskId: string, targetPriority: Priority) => {
    try {
      await api.updateTask(taskId, { priority: targetPriority });
      onChanged();
    } catch (err) {
      onError?.(String(err));
    }
  };

  const handleDrop = async (targetPriority: Priority, e: React.DragEvent) => {
    e.preventDefault();
    setDragOver(null);
    const taskId = e.dataTransfer.getData("text/task-id");
    const sourcePriority = e.dataTransfer.getData("text/task-priority") as Priority;
    if (!taskId || sourcePriority === targetPriority) return;
    await movePriority(taskId, targetPriority);
  };

  return (
    <div className="h-full flex flex-col">
      <div className="mb-5">
        <h1 className="paper-heading text-[24px] font-semibold" style={{ color: "var(--ink)" }}>
          Matriz de Eisenhower
        </h1>
        <p className="text-xs mt-0.5" style={{ color: "var(--ink-muted)" }}>
          Arraste ou use o seletor P1–P4 para mover tarefas entre quadrantes sem alterar datas nem prazos.
        </p>
      </div>

      <div className="grid grid-cols-1 md:grid-cols-2 gap-4 flex-1 min-h-0">
        {QUADRANTS.map((q) => {
          const items = matrix[q.key];
          const isOver = dragOver === q.priority;
          return (
            <section
              key={q.priority}
              onDragOver={(e) => {
                e.preventDefault();
                setDragOver(q.priority);
              }}
              onDragLeave={() => setDragOver((curr) => (curr === q.priority ? null : curr))}
              onDrop={(e) => void handleDrop(q.priority, e)}
              className="rounded-lg p-4 flex flex-col min-h-[240px] transition-colors"
              style={{
                backgroundColor: isOver ? q.soft : "var(--paper-sheet)",
                border: `1px solid ${isOver ? q.ink : "var(--hairline)"}`,
              }}
            >
              <header className="flex items-baseline justify-between mb-3 pb-2 border-b border-[var(--hairline)]">
                <div className="flex items-baseline gap-2">
                  <span
                    className="text-xs font-semibold tabular px-1.5 py-0.5 rounded"
                    style={{ backgroundColor: q.soft, color: q.ink }}
                  >
                    {q.priority.toUpperCase()}
                  </span>
                  <h2 className="text-sm font-semibold" style={{ color: "var(--ink)" }}>
                    {q.title}
                  </h2>
                  <span className="text-xs" style={{ color: "var(--ink-muted)" }}>
                    {q.subtitle}
                  </span>
                </div>
                <div className="flex items-center gap-2">
                  <span className="text-xs tabular" style={{ color: "var(--ink-muted)" }}>
                    {items.length}
                  </span>
                  <button
                    type="button"
                    onClick={() => setAddingIn(addingIn === q.priority ? null : q.priority)}
                    className="text-xs px-1.5 py-0.5 rounded cursor-pointer hover:bg-[var(--paper-hover)]"
                    style={{ color: "var(--ink-secondary)" }}
                  >
                    +
                  </button>
                </div>
              </header>

              {addingIn === q.priority && (
                <div className="mb-3">
                  <QuickAdd
                    autoFocus
                    existingProjects={structure.projects}
                    defaultPriority={q.priority}
                    placeholder={`Nova tarefa ${q.priority.toUpperCase()}...`}
                    onCreated={onChanged}
                    onError={onError}
                    onClose={() => setAddingIn(null)}
                  />
                </div>
              )}

              <div className="flex-1 overflow-y-auto subtle-scroll space-y-1">
                {items.length === 0 ? (
                  <p className="text-xs py-6 text-center" style={{ color: "var(--ink-muted)" }}>
                    Nenhuma tarefa neste quadrante
                  </p>
                ) : (
                  items.map((task) => {
                    const project = task.project_id
                      ? structure.projects.find((p) => p.id === task.project_id)
                      : null;
                    return (
                      <div
                        key={task.id}
                        draggable
                        onDragStart={(e) => {
                          e.dataTransfer.setData("text/task-id", task.id);
                          e.dataTransfer.setData("text/task-priority", task.priority);
                          e.dataTransfer.effectAllowed = "move";
                        }}
                        className="group flex items-start gap-2.5 px-2 py-1.5 rounded cursor-grab active:cursor-grabbing hover:bg-[var(--paper-hover)]"
                      >
                        <button
                          type="button"
                          disabled={busyId === task.id}
                          aria-label={`Concluir ${task.title}`}
                          onClick={async () => {
                            if (busyId === task.id) return;
                            setBusyId(task.id);
                            try {
                              await api.completeTask(task.id);
                              onUndoable(`"${task.title}" concluída`, () => api.reopenTask(task.id));
                              onChanged();
                            } catch (err) {
                              onError?.(String(err));
                            } finally {
                              setBusyId(null);
                            }
                          }}
                          className="mt-0.5 w-4 h-4 rounded-full flex items-center justify-center shrink-0 cursor-pointer"
                          style={{ border: `1.5px solid ${q.ink}` }}
                          title="Concluir tarefa"
                        >
                          <CheckIcon className="w-2.5 h-2.5 opacity-0 group-hover:opacity-45" />
                        </button>
                        <div className="flex-1 min-w-0">
                          <div className="text-[13.5px] leading-snug" style={{ color: "var(--ink)" }}>
                            {task.title}
                          </div>
                          {project && (
                            <div className="text-[11px]" style={{ color: "var(--ink-muted)" }}>
                              {project.name}
                            </div>
                          )}
                        </div>
                        <div className="flex items-center gap-2 text-[11px] tabular shrink-0 mt-0.5">
                          {task.planned_date && (
                            <span style={{ color: "var(--ink-secondary)" }}>
                              {formatShortDate(task.planned_date, todayIso)}
                            </span>
                          )}
                          {task.deadline && (
                            <span
                              className="inline-flex items-center gap-0.5"
                              style={{
                                color: task.deadline <= todayIso ? "var(--p1)" : "var(--p3)",
                              }}
                            >
                              <FlagIcon className="w-3 h-3" />
                              {formatShortDate(task.deadline, todayIso)}
                            </span>
                          )}
                          <select
                            aria-label={`Mover prioridade de ${task.title}`}
                            value={task.priority}
                            onChange={(e) =>
                              void movePriority(task.id, e.target.value as Priority)
                            }
                            className="opacity-0 group-hover:opacity-100 focus-visible:opacity-100 text-[11px] rounded px-1 py-0.2 border border-[var(--hairline)] bg-transparent cursor-pointer"
                          >
                            <option value="p1">P1</option>
                            <option value="p2">P2</option>
                            <option value="p3">P3</option>
                            <option value="p4">P4</option>
                          </select>
                        </div>
                      </div>
                    );
                  })
                )}
              </div>
            </section>
          );
        })}
      </div>
    </div>
  );
};
