import React, { useEffect, useState } from "react";
import { api, formatShortDate } from "../api";
import type {
  ActiveView,
  Project,
  ProjectCompletion,
  Section,
  StructureSummary,
  Task,
} from "../types";
import { ConfirmButton, EditableName } from "./Common";
import { FlagIcon, PlusIcon, ProgressRing, TrashIcon } from "./Icons";
import { QuickAdd } from "./QuickAdd";

const outlineButton =
  "px-2 py-1 rounded border border-[var(--hairline)] cursor-pointer hover:bg-[var(--paper-hover)]";
const fieldClass = "rounded px-1.5 py-0.5 bg-transparent border border-[var(--hairline)]";

interface ProjectViewProps {
  project: Project;
  structure: StructureSummary;
  tasks: Task[];
  todayIso: string;
  showCompleted: boolean;
  onToggleCompleted: () => void;
  renderTaskRows: (list: Task[]) => React.ReactNode;
  onSelectView: (view: ActiveView) => void;
  /** Runs a mutation, reports its error and refreshes. Resolves to false when it failed. */
  onAction: (fn: () => Promise<unknown>) => Promise<boolean>;
  onUndoable: (message: string, undo: () => Promise<unknown>) => void;
  onChanged: () => void;
  onError: (msg: string) => void;
}

interface NameFormProps {
  placeholder: string;
  onSubmit: (name: string) => Promise<boolean>;
  onClose: () => void;
}

const NameForm: React.FC<NameFormProps> = ({ placeholder, onSubmit, onClose }) => {
  const [name, setName] = useState("");
  return (
    <form
      onSubmit={async (e) => {
        e.preventDefault();
        if (name.trim() && (await onSubmit(name.trim()))) onClose();
      }}
      className="mb-4 flex items-center gap-2 p-2.5 rounded-lg border border-[var(--hairline)]"
      style={{ backgroundColor: "var(--paper-sheet)" }}
    >
      <input
        type="text"
        autoFocus
        value={name}
        onChange={(e) => setName(e.target.value)}
        onKeyDown={(e) => {
          if (e.key === "Escape") onClose();
        }}
        placeholder={placeholder}
        aria-label={placeholder}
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
  );
};

export const ProjectView: React.FC<ProjectViewProps> = ({
  project,
  structure,
  tasks,
  todayIso,
  showCompleted,
  onToggleCompleted,
  renderTaskRows,
  onSelectView,
  onAction,
  onUndoable,
  onChanged,
  onError,
}) => {
  const [form, setForm] = useState<"section" | "subproject" | null>(null);
  const [addingInSection, setAddingInSection] = useState<string | null>(null);
  const [askingCompletion, setAskingCompletion] = useState(false);
  const [notes, setNotes] = useState(project.notes);
  const [newTag, setNewTag] = useState("");

  useEffect(() => setNotes(project.notes), [project.notes]);

  const parent = project.parent_project_id
    ? structure.projects.find((p) => p.id === project.parent_project_id)
    : null;
  const children = structure.projects.filter((p) => p.parent_project_id === project.id);
  const sections = structure.sections.filter((s) => s.project_id === project.id);
  const sectionIds = new Set(sections.map((s) => s.id));
  const unsectioned = tasks.filter((t) => !t.section_id || !sectionIds.has(t.section_id));
  const isSomeday = project.schedule_state === "someday";
  const openCount = project.progress_total - project.progress_done;
  const tagNames = project.tags.map((t) => t.name);

  const update = (input: Parameters<typeof api.updateProject>[1]) =>
    onAction(() => api.updateProject(project.id, input));

  const complete = async (includePending: boolean) => {
    setAskingCompletion(false);
    const completed: { value: ProjectCompletion | null } = { value: null };
    const ok = await onAction(async () => {
      completed.value = await api.completeProject(project.id, includePending);
    });
    if (!ok || !completed.value) return;
    const { project: done, completed_project_ids, completed_task_ids } = completed.value;
    onSelectView({ kind: "today" });
    onUndoable(`Projeto "${project.name}" concluído`, () =>
      api.undoProjectCompletion(done.id, completed_project_ids, completed_task_ids),
    );
  };

  const moveToTrash = async () => {
    if (!(await onAction(() => api.softDeleteProject(project.id)))) return;
    onSelectView({ kind: "today" });
    onUndoable(`Projeto "${project.name}" movido para a Lixeira`, () =>
      api.restoreProject(project.id),
    );
  };

  const renderSection = (section: Section) => {
    const sectionTasks = tasks.filter((t) => t.section_id === section.id);
    const adding = addingInSection === section.id;
    return (
      <section key={section.id} className="mb-6">
        <div
          className="flex items-center justify-between gap-2 pb-1.5 mb-2 border-b"
          style={{ borderColor: "var(--hairline)" }}
        >
          <EditableName
            value={section.name}
            label="Nome da seção"
            className="flex-1 text-sm font-semibold"
            style={{ color: "var(--accent)" }}
            onSave={(name) => onAction(() => api.renameSection(section.id, name))}
          />
          <button
            type="button"
            onClick={() => setAddingInSection(adding ? null : section.id)}
            aria-label={`Nova tarefa em ${section.name}`}
            aria-expanded={adding}
            className="p-1 rounded cursor-pointer hover:bg-[var(--paper-hover)]"
            style={{ color: "var(--ink-muted)" }}
          >
            <PlusIcon className="w-3.5 h-3.5" />
          </button>
          <ConfirmButton
            label="Remover"
            danger={false}
            onConfirm={() => void onAction(() => api.softDeleteSection(section.id))}
          />
        </div>
        {adding && (
          <div className="mb-2">
            <QuickAdd
              autoFocus
              existingProjects={structure.projects}
              defaultProjectId={project.id}
              defaultSectionId={section.id}
              defaultScheduleState="anytime"
              placeholder={`Nova tarefa em ${section.name}...`}
              onCreated={onChanged}
              onError={onError}
              onClose={() => setAddingInSection(null)}
            />
          </div>
        )}
        {sectionTasks.length > 0 ? (
          renderTaskRows(sectionTasks)
        ) : (
          <p className="text-xs px-2.5 py-2" style={{ color: "var(--ink-muted)" }}>
            Sem tarefas nesta seção
          </p>
        )}
      </section>
    );
  };

  return (
    <div className="max-w-[760px] mx-auto">
      <header className="mb-5">
        {parent && (
          <button
            type="button"
            onClick={() => onSelectView({ kind: "project", id: parent.id })}
            className="text-xs mb-1 cursor-pointer hover:underline"
            style={{ color: "var(--ink-muted)" }}
          >
            {parent.name}
          </button>
        )}

        <div className="flex items-center gap-2.5">
          <ProgressRing done={project.progress_done} total={project.progress_total} size={20} />
          <h1 className="flex-1 min-w-0 flex">
            <EditableName
              value={project.name}
              label="Nome do projeto"
              className="paper-heading text-[24px] font-semibold w-full"
              onSave={(name) => update({ name })}
            />
          </h1>
          {isSomeday && (
            <span
              className="text-xs px-2 py-0.5 rounded shrink-0"
              style={{ backgroundColor: "var(--p4-soft)", color: "var(--ink-secondary)" }}
            >
              Algum dia
            </span>
          )}
          {project.deadline && (
            <span
              className="inline-flex items-center gap-1 text-xs tabular px-2 py-0.5 rounded shrink-0"
              style={{ backgroundColor: "var(--p3-soft)", color: "var(--p3)" }}
            >
              <FlagIcon className="w-3 h-3" />
              Prazo {formatShortDate(project.deadline, todayIso)}
            </span>
          )}
        </div>

        <textarea
          value={notes}
          aria-label="Notas do projeto"
          placeholder="Notas do projeto..."
          rows={notes ? Math.min(6, notes.split("\n").length) : 1}
          onChange={(e) => setNotes(e.target.value)}
          onBlur={() => {
            if (notes !== project.notes) void update({ notes });
          }}
          className="w-full mt-1.5 text-[13px] bg-transparent resize-none rounded placeholder:text-[var(--ink-faint)]"
          style={{ color: "var(--ink-secondary)" }}
        />

        <div className="mt-1.5 flex flex-wrap items-center gap-1.5 text-xs">
          {tagNames.map((name) => (
            <span
              key={name}
              className="inline-flex items-center gap-1 px-2 py-0.5 rounded"
              style={{ backgroundColor: "var(--p4-soft)", color: "var(--ink-secondary)" }}
            >
              <button
                type="button"
                onClick={() => onSelectView({ kind: "tag", name })}
                className="cursor-pointer hover:underline"
              >
                @{name}
              </button>
              <button
                type="button"
                aria-label={`Remover tag ${name}`}
                onClick={() => void update({ tag_names: tagNames.filter((n) => n !== name) })}
                className="cursor-pointer opacity-70 hover:opacity-100"
              >
                ×
              </button>
            </span>
          ))}
          <form
            onSubmit={async (e) => {
              e.preventDefault();
              const clean = newTag.trim().replace(/^@/, "");
              if (!clean) return;
              if (await update({ tag_names: [...new Set([...tagNames, clean])] })) setNewTag("");
            }}
          >
            <input
              type="text"
              value={newTag}
              onChange={(e) => setNewTag(e.target.value)}
              placeholder="+ @tag do projeto"
              aria-label="Adicionar tag ao projeto"
              className="w-32 px-1.5 py-0.5 rounded bg-transparent border border-transparent focus:border-[var(--hairline)] outline-none"
              style={{ color: "var(--ink-muted)" }}
            />
          </form>
        </div>

        <div
          className="mt-3 flex flex-wrap items-center gap-2 text-xs"
          style={{ color: "var(--ink-secondary)" }}
        >
          <label className="inline-flex items-center gap-1.5">
            <span style={{ color: "var(--ink-muted)" }}>Prazo</span>
            <input
              type="date"
              value={project.deadline ?? ""}
              onChange={(e) => void update({ deadline: e.target.value || null })}
              className={`${fieldClass} tabular`}
            />
          </label>
          {!project.parent_project_id && structure.areas.length > 0 && (
            <label className="inline-flex items-center gap-1.5">
              <span style={{ color: "var(--ink-muted)" }}>Área</span>
              <select
                value={project.area_id ?? ""}
                onChange={(e) => void update({ area_id: e.target.value || null })}
                className={`${fieldClass} max-w-[160px]`}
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
          <button
            type="button"
            onClick={() => void update({ schedule_state: isSomeday ? "anytime" : "someday" })}
            className={outlineButton}
          >
            {isSomeday ? "Ativar projeto" : "Estacionar em Algum dia"}
          </button>
          {!project.parent_project_id && (
            <button
              type="button"
              onClick={() => setForm(form === "subproject" ? null : "subproject")}
              className={outlineButton}
            >
              + Subprojeto
            </button>
          )}
          <button
            type="button"
            onClick={() => setForm(form === "section" ? null : "section")}
            className={outlineButton}
          >
            + Seção
          </button>
          <button
            type="button"
            onClick={() =>
              openCount > 0 || children.length > 0 ? setAskingCompletion(true) : void complete(false)
            }
            className={outlineButton}
            style={{ color: "var(--accent)" }}
          >
            Concluir projeto
          </button>
          <button
            type="button"
            onClick={() => void moveToTrash()}
            className="ml-auto inline-flex items-center gap-1 px-2 py-1 rounded cursor-pointer hover:bg-[var(--p1-soft)]"
            style={{ color: "var(--p1)" }}
          >
            <TrashIcon className="w-3.5 h-3.5" />
            Lixeira
          </button>
        </div>
      </header>

      {askingCompletion && (
        <div
          role="group"
          aria-label="Concluir projeto com pendências"
          className="mb-4 p-3 rounded-lg border flex flex-wrap items-center gap-2 text-xs"
          style={{ backgroundColor: "var(--paper-sheet)", borderColor: "var(--hairline-strong)" }}
        >
          <span className="flex-1 min-w-[200px]">
            {openCount > 0
              ? `Este projeto tem ${openCount} ${openCount === 1 ? "tarefa aberta" : "tarefas abertas"}.`
              : "Este projeto tem subprojetos ativos."}
          </span>
          <button
            type="button"
            autoFocus
            onClick={() => void complete(true)}
            className="px-2.5 py-1 rounded cursor-pointer"
            style={{ backgroundColor: "var(--accent-bg)", color: "#ffffff" }}
          >
            Concluir tudo
          </button>
          <button type="button" onClick={() => void complete(false)} className={outlineButton}>
            Só o projeto
          </button>
          <button
            type="button"
            onClick={() => setAskingCompletion(false)}
            className="px-2 py-1 rounded cursor-pointer"
            style={{ color: "var(--ink-muted)" }}
          >
            Cancelar
          </button>
        </div>
      )}

      {form === "subproject" && (
        <NameForm
          key="subproject"
          placeholder="Nome do subprojeto (ex: Mecânica dos Fluidos)..."
          onSubmit={(name) =>
            onAction(() => api.createProject({ name, parent_project_id: project.id }))
          }
          onClose={() => setForm(null)}
        />
      )}
      {form === "section" && (
        <NameForm
          key="section"
          placeholder="Nome da seção (ex: Prova 1)..."
          onSubmit={(name) => onAction(() => api.createSection(project.id, name))}
          onClose={() => setForm(null)}
        />
      )}

      {children.length > 0 && (
        <div className="mb-6 grid grid-cols-1 sm:grid-cols-2 gap-2">
          {children.map((child) => (
            <ProjectCard
              key={child.id}
              project={child}
              onOpen={() => onSelectView({ kind: "project", id: child.id })}
            />
          ))}
        </div>
      )}

      <div className="mb-6">
        <QuickAdd
          existingProjects={structure.projects}
          defaultProjectId={project.id}
          defaultScheduleState="anytime"
          placeholder={`Nova tarefa em ${project.name}...`}
          onCreated={onChanged}
          onError={onError}
        />
      </div>

      {unsectioned.length > 0 && <div className="mb-6">{renderTaskRows(unsectioned)}</div>}
      {sections.map(renderSection)}

      {(project.progress_done > 0 || showCompleted) && (
        <button
          type="button"
          onClick={onToggleCompleted}
          aria-pressed={showCompleted}
          className="text-xs px-2.5 py-1 rounded cursor-pointer hover:bg-[var(--paper-hover)]"
          style={{ color: "var(--ink-muted)" }}
        >
          {showCompleted ? "Ocultar concluídas" : "Mostrar concluídas"}
        </button>
      )}
    </div>
  );
};

export const ProjectCard: React.FC<{ project: Project; onOpen: () => void }> = ({
  project,
  onOpen,
}) => (
  <button
    type="button"
    onClick={onOpen}
    className="flex items-center gap-2.5 px-3 py-2 rounded-md border text-left cursor-pointer transition-colors hover:bg-[var(--paper-hover)]"
    style={{ backgroundColor: "var(--paper-sheet)", borderColor: "var(--hairline)" }}
  >
    <ProgressRing done={project.progress_done} total={project.progress_total} />
    <span className="flex-1 text-sm font-medium truncate">{project.name}</span>
    <span className="text-xs tabular" style={{ color: "var(--ink-muted)" }}>
      {project.progress_done}/{project.progress_total}
    </span>
  </button>
);
