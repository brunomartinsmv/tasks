import React, { useState } from "react";
import { api, localTodayIso } from "../api";
import type { CountdownDirection, CountdownView, StructureSummary, Task } from "../types";
import { FlagIcon, PinIcon, PlusIcon, TrashIcon } from "./Icons";

interface CountdownsViewProps {
  countdowns: CountdownView[];
  structure: StructureSummary;
  tasksWithDeadlines: Task[];
  onChanged: () => void;
  onError?: (msg: string) => void;
  onUndoable: (message: string, undo: () => Promise<unknown>) => void;
}

function formatDayHeadline(view: CountdownView): { big: string; sub: string; urgent: boolean } {
  const d = view.days_delta;
  if (view.countdown.direction === "up") {
    if (d === 0) return { big: "Hoje", sub: "início", urgent: false };
    if (d > 0) return { big: `${d}`, sub: d === 1 ? "dia desde" : "dias desde", urgent: false };
    return { big: `${Math.abs(d)}`, sub: "dias até iniciar", urgent: false };
  }
  if (d === 0) return { big: "Hoje", sub: "chegou o dia", urgent: true };
  if (d > 0) return { big: `${d}`, sub: d === 1 ? "dia restante" : "dias restantes", urgent: d <= 3 };
  return {
    big: `${Math.abs(d)}`,
    sub: Math.abs(d) === 1 ? "dia passado" : "dias passados",
    urgent: true,
  };
}

function formatIsoPt(iso: string): string {
  const [y, m, d] = iso.split("-");
  return `${d}/${m}/${y}`;
}

export const CountdownsView: React.FC<CountdownsViewProps> = ({
  countdowns,
  structure,
  tasksWithDeadlines,
  onChanged,
  onError,
  onUndoable,
}) => {
  const [formOpen, setFormOpen] = useState(false);
  const [editingId, setEditingId] = useState<string | null>(null);
  const [title, setTitle] = useState("");
  const [targetDate, setTargetDate] = useState(localTodayIso());
  const [direction, setDirection] = useState<CountdownDirection>("down");
  const [repeatYearly, setRepeatYearly] = useState(false);
  const [pinned, setPinned] = useState(true);
  const [linkValue, setLinkValue] = useState("");
  const [savedLink, setSavedLink] = useState("");
  const [linkFilter, setLinkFilter] = useState("");

  const projectsWithDeadlines = structure.projects.filter((p) => p.deadline !== null);

  const handleLinkChange = (val: string) => {
    setLinkValue(val);
    if (val) setRepeatYearly(false);
    if (val.startsWith("p:")) {
      const p = projectsWithDeadlines.find((x) => x.id === val.slice(2));
      if (p) {
        if (!title.trim()) setTitle(p.name);
        if (p.deadline) setTargetDate(p.deadline);
        setDirection("down");
      }
    } else if (val.startsWith("t:")) {
      const t = tasksWithDeadlines.find((x) => x.id === val.slice(2));
      if (t) {
        if (!title.trim()) setTitle(t.title);
        if (t.deadline) setTargetDate(t.deadline);
        setDirection("down");
      }
    }
  };

  const openForm = (view: CountdownView | null) => {
    const cd = view?.countdown;
    const link = cd?.project_id ? `p:${cd.project_id}` : cd?.task_id ? `t:${cd.task_id}` : "";
    const dir = cd?.direction ?? "down";
    setEditingId(cd?.id ?? null);
    setTitle(cd?.title ?? "");
    setTargetDate(cd?.target_date ?? localTodayIso());
    setDirection(dir);
    setRepeatYearly(Boolean(cd?.repeat_yearly) && dir === "down" && !link);
    setPinned(cd?.pinned ?? true);
    setLinkValue(link);
    setSavedLink(link);
    setLinkFilter("");
    setFormOpen(true);
  };

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!title.trim() && !linkValue) return;
    try {
      const effectiveRepeatYearly = direction === "down" && !linkValue ? repeatYearly : false;
      const input = { direction, repeat_yearly: effectiveRepeatYearly, pinned };
      const link = {
        project_id: linkValue.startsWith("p:") ? linkValue.slice(2) : null,
        task_id: linkValue.startsWith("t:") ? linkValue.slice(2) : null,
      };
      if (editingId) {
        await api.updateCountdown(editingId, {
          ...input,
          // Unchanged links are omitted: the core rejects links to items now in the Trash.
          ...(linkValue !== savedLink ? link : {}),
          title: title.trim() || undefined,
          target_date: targetDate || undefined,
        });
      } else {
        await api.createCountdown({
          ...input,
          ...link,
          title: title.trim(),
          target_date: targetDate || null,
        });
      }
      setFormOpen(false);
      onChanged();
    } catch (err) {
      onError?.(String(err));
    }
  };

  return (
    <div className="max-w-[760px] mx-auto">
      <header className="mb-5 flex items-baseline justify-between gap-4">
        <div>
          <h1 className="paper-heading text-[24px] font-semibold">Countdown</h1>
          <p className="text-xs mt-0.5" style={{ color: "var(--ink-muted)" }}>
            Marcos de data independentes ou espelhados automaticamente de Prazos de Projetos e Tarefas.
          </p>
        </div>
        <button
          type="button"
          onClick={() => (formOpen ? setFormOpen(false) : openForm(null))}
          className="inline-flex items-center gap-1.5 text-xs font-medium px-3 py-1.5 rounded-md cursor-pointer"
          style={{ backgroundColor: "var(--accent-bg)", color: "#ffffff" }}
        >
          <PlusIcon className="w-3.5 h-3.5" />
          Novo countdown
        </button>
      </header>

      {formOpen && (
        <form key={editingId ?? "new"} onSubmit={handleSubmit} className="task-sheet rounded-lg p-4 mb-6 space-y-3">
          <input
            type="text"
            autoFocus
            value={title}
            onChange={(e) => setTitle(e.target.value)}
            placeholder="Título do marco (ex: Defesa do mestrado, Viagem, Dias sem açúcar)..."
            className="w-full text-[15px] font-medium bg-transparent outline-none pb-2 border-b border-[var(--hairline)]"
          />

          <div className="flex flex-wrap items-center gap-4 text-xs">
            <label className="inline-flex items-center gap-1.5 flex-wrap">
              <span style={{ color: "var(--ink-muted)" }}>Origem</span>
              {tasksWithDeadlines.length > 15 && (
                <input
                  type="search"
                  value={linkFilter}
                  onChange={(e) => setLinkFilter(e.target.value)}
                  placeholder="Filtrar tarefa..."
                  aria-label="Filtrar tarefas com prazo"
                  className="rounded px-2 py-1 bg-transparent border border-[var(--hairline)] w-32"
                />
              )}
              <select
                value={linkValue}
                onChange={(e) => handleLinkChange(e.target.value)}
                className="rounded px-2 py-1 bg-transparent border border-[var(--hairline)] max-w-[240px]"
              >
                <option value="">Data livre</option>
                {projectsWithDeadlines.length > 0 && (
                  <optgroup label="Espelhar Prazo de Projeto">
                    {projectsWithDeadlines.map((p) => (
                      <option key={p.id} value={`p:${p.id}`}>
                        {p.name} ({p.deadline})
                      </option>
                    ))}
                  </optgroup>
                )}
                {tasksWithDeadlines.length > 0 && (
                  <optgroup label="Espelhar Prazo de Tarefa">
                    {tasksWithDeadlines
                      .filter(
                        (t) =>
                          !linkFilter.trim() ||
                          t.title.toLowerCase().includes(linkFilter.trim().toLowerCase()) ||
                          linkValue === `t:${t.id}`,
                      )
                      .map((t) => (
                        <option key={t.id} value={`t:${t.id}`}>
                          {t.title} ({t.deadline})
                        </option>
                      ))}
                  </optgroup>
                )}
              </select>
            </label>

            {!linkValue && (
              <label className="inline-flex items-center gap-1.5">
                <span style={{ color: "var(--ink-muted)" }}>Data</span>
                <input
                  type="date"
                  value={targetDate}
                  onChange={(e) => setTargetDate(e.target.value)}
                  className="rounded px-2 py-1 bg-transparent border border-[var(--hairline)] tabular"
                />
              </label>
            )}

            <label className="inline-flex items-center gap-1.5">
              <span style={{ color: "var(--ink-muted)" }}>Modo</span>
              <select
                value={direction}
                onChange={(e) => {
                  const next = e.target.value as CountdownDirection;
                  setDirection(next);
                  if (next === "up") setRepeatYearly(false);
                }}
                className="rounded px-2 py-1 bg-transparent border border-[var(--hairline)]"
              >
                <option value="down">Contagem regressiva</option>
                <option value="up">Contagem progressiva</option>
              </select>
            </label>
          </div>

          <div className="flex flex-wrap items-center gap-5 text-xs" style={{ color: "var(--ink-secondary)" }}>
            <label className="inline-flex items-center gap-1.5 cursor-pointer">
              <input
                type="checkbox"
                checked={pinned}
                onChange={(e) => setPinned(e.target.checked)}
              />
              Fixar discretamente em Hoje
            </label>
            {direction === "down" && !linkValue && (
              <label className="inline-flex items-center gap-1.5 cursor-pointer">
                <input
                  type="checkbox"
                  checked={repeatYearly}
                  onChange={(e) => setRepeatYearly(e.target.checked)}
                />
                Repetir anualmente
              </label>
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
              {editingId ? "Salvar countdown" : "Criar countdown"}
            </button>
          </div>
        </form>
      )}

      {countdowns.length === 0 ? (
        <div className="py-16 text-center">
          <p className="text-sm" style={{ color: "var(--ink-secondary)" }}>
            Nenhum countdown criado ainda.
          </p>
          <p className="text-xs mt-1" style={{ color: "var(--ink-muted)" }}>
            Acompanhe datas importantes ou fixe o prazo de um Projeto para vê-lo em Hoje.
          </p>
        </div>
      ) : (
        <div className="grid grid-cols-1 sm:grid-cols-2 gap-3">
          {countdowns.map((view) => {
            const { countdown } = view;
            const headline = formatDayHeadline(view);
            return (
              <article
                key={countdown.id}
                className="rounded-lg p-4 border flex items-center justify-between gap-4"
                style={{
                  backgroundColor: "var(--paper-sheet)",
                  borderColor: "var(--hairline)",
                }}
              >
                <div className="min-w-0 flex-1">
                  <div className="flex items-center gap-2">
                    <h2 className="text-[15px] font-medium truncate" style={{ color: "var(--ink)" }}>
                      {countdown.title}
                    </h2>
                  </div>
                  <div
                    className="flex flex-wrap items-center gap-2 mt-1 text-xs tabular"
                    style={{ color: "var(--ink-muted)" }}
                  >
                    <span>{formatIsoPt(view.effective_date)}</span>
                    {view.linked_name && (
                      <span
                        className="inline-flex items-center gap-1 px-1.5 py-0.2 rounded"
                        style={{ backgroundColor: "var(--p4-soft)", color: "var(--ink-secondary)" }}
                      >
                        <FlagIcon className="w-3 h-3" />
                        {view.linked_kind === "project" ? "Projeto" : "Tarefa"}
                      </span>
                    )}
                    {countdown.repeat_yearly &&
                      countdown.direction === "down" &&
                      !view.linked_name && <span>Anual</span>}
                  </div>

                  <div className="mt-3 flex items-center gap-2 text-xs">
                    <button
                      type="button"
                      onClick={async () => {
                        try {
                          await api.updateCountdown(countdown.id, { pinned: !countdown.pinned });
                          onChanged();
                        } catch (err) {
                          onError?.(String(err));
                        }
                      }}
                      className="inline-flex items-center gap-1 px-2 py-0.5 rounded cursor-pointer hover:bg-[var(--paper-hover)]"
                      style={{
                        color: countdown.pinned ? "var(--accent)" : "var(--ink-muted)",
                        backgroundColor: countdown.pinned ? "var(--accent-soft)" : "transparent",
                      }}
                    >
                      <PinIcon className="w-3 h-3" />
                      {countdown.pinned ? "Fixado em Hoje" : "Fixar em Hoje"}
                    </button>
                    <button
                      type="button"
                      onClick={() => openForm(view)}
                      className="px-2 py-0.5 rounded cursor-pointer hover:bg-[var(--paper-hover)]"
                      style={{ color: "var(--ink-muted)" }}
                    >
                      Editar
                    </button>
                    <button
                      type="button"
                      onClick={async () => {
                        try {
                          await api.softDeleteCountdown(countdown.id);
                          onUndoable(`"${countdown.title}" movido para a Lixeira`, () =>
                            api.restoreCountdown(countdown.id),
                          );
                          if (editingId === countdown.id) setFormOpen(false);
                          onChanged();
                        } catch (err) {
                          onError?.(String(err));
                        }
                      }}
                      className="inline-flex items-center gap-1 px-2 py-0.5 rounded cursor-pointer hover:bg-[var(--p1-soft)]"
                      style={{ color: "var(--ink-muted)" }}
                      title="Mover para a Lixeira"
                      aria-label={`Mover ${countdown.title} para a Lixeira`}
                    >
                      <TrashIcon className="w-3.5 h-3.5" />
                    </button>
                  </div>
                </div>

                <div className="text-right shrink-0 pl-2">
                  <div
                    className="text-[28px] font-semibold leading-none tabular"
                    style={{ color: headline.urgent ? "var(--p1)" : "var(--ink)" }}
                  >
                    {headline.big}
                  </div>
                  <div className="text-[11px] mt-1" style={{ color: "var(--ink-muted)" }}>
                    {headline.sub}
                  </div>
                </div>
              </article>
            );
          })}
        </div>
      )}
    </div>
  );
};
