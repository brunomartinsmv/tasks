import React from "react";
import { api } from "../api";
import type { CheckinStatus, TrashBundle } from "../types";
import { ConfirmButton } from "./Common";

interface TrashViewProps {
  trash: TrashBundle;
  /** Runs a mutation, reports its error and refreshes the view. */
  onAction: (fn: () => Promise<unknown>) => void;
}

interface TrashGroup {
  title: string;
  items: { id: string; label: string }[];
  restore: (id: string) => Promise<unknown>;
  purge: (id: string) => Promise<unknown>;
}

const checkinStatusLabel: Record<CheckinStatus, string> = {
  done: "concluído",
  partial: "parcial",
  skipped: "pulado",
};

function trashGroups(trash: TrashBundle): TrashGroup[] {
  const named = (list: { id: string; name: string }[]) =>
    list.map(({ id, name }) => ({ id, label: name }));
  const titled = (list: { id: string; title: string }[]) =>
    list.map(({ id, title }) => ({ id, label: title }));

  return [
    { title: "Tarefas", items: titled(trash.tasks), restore: api.restoreTask, purge: api.purgeTask },
    { title: "Hábitos", items: named(trash.habits), restore: api.restoreHabit, purge: api.purgeHabit },
    {
      title: "Countdowns",
      items: titled(trash.countdowns),
      restore: api.restoreCountdown,
      purge: api.purgeCountdown,
    },
    {
      title: "Projetos",
      items: named(trash.projects),
      restore: api.restoreProject,
      purge: api.purgeProject,
    },
    { title: "Áreas", items: named(trash.areas), restore: api.restoreArea, purge: api.purgeArea },
    {
      title: "Seções",
      items: named(trash.sections),
      restore: api.restoreSection,
      purge: api.purgeSection,
    },
    {
      title: "Passos de checklist",
      items: titled(trash.checklist_items),
      restore: api.restoreChecklistItem,
      purge: api.purgeChecklistItem,
    },
    {
      title: "Check-ins de hábitos",
      items: trash.habit_checkins.map((c) => ({
        id: c.id,
        label: `${c.date.split("-").reverse().join("/")} (${checkinStatusLabel[c.status]})`,
      })),
      restore: api.restoreHabitCheckin,
      purge: api.purgeHabitCheckin,
    },
  ].filter((group) => group.items.length > 0);
}

export const TrashView: React.FC<TrashViewProps> = ({ trash, onAction }) => {
  const groups = trashGroups(trash);

  return (
    <div className="max-w-[760px] mx-auto">
      <header className="mb-5 flex items-baseline justify-between gap-4">
        <div>
          <h1 className="paper-heading text-[24px] font-semibold">Lixeira</h1>
          <p className="text-xs mt-0.5" style={{ color: "var(--ink-muted)" }}>
            Itens excluídos manualmente ou via MCP permanecem aqui até você restaurar ou esvaziar.
          </p>
        </div>
        {groups.length > 0 && (
          <ConfirmButton label="Esvaziar lixeira" onConfirm={() => onAction(api.emptyTrash)} />
        )}
      </header>

      {groups.length === 0 ? (
        <p className="py-16 text-center text-sm" style={{ color: "var(--ink-muted)" }}>
          A lixeira está vazia.
        </p>
      ) : (
        <div className="space-y-4">
          {groups.map((group) => (
            <section key={group.title} className="space-y-1">
              <h2 className="text-xs font-semibold mb-1.5" style={{ color: "var(--ink-muted)" }}>
                {group.title}
              </h2>
              {group.items.map((item) => (
                <div
                  key={item.id}
                  className="flex items-center justify-between gap-3 px-3 py-2 rounded-md border"
                  style={{ backgroundColor: "var(--paper-sheet)", borderColor: "var(--hairline)" }}
                >
                  <span className="text-sm tabular min-w-0 truncate">{item.label}</span>
                  <div className="flex items-center gap-2 text-xs shrink-0">
                    <button
                      type="button"
                      aria-label={`Restaurar ${item.label}`}
                      onClick={() => onAction(() => group.restore(item.id))}
                      className="px-2 py-0.5 rounded cursor-pointer hover:bg-[var(--paper-hover)]"
                      style={{ color: "var(--accent)" }}
                    >
                      Restaurar
                    </button>
                    <ConfirmButton
                      label="Apagar"
                      onConfirm={() => onAction(() => group.purge(item.id))}
                    />
                  </div>
                </div>
              ))}
            </section>
          ))}
        </div>
      )}
    </div>
  );
};
