import React, { useEffect, useRef, useState } from "react";
import { api } from "../api";
import type { ActiveView, Project, SidebarCounts, StructureSummary } from "../types";
import {
  AreaIcon,
  CalendarIcon,
  FocusIcon,
  HabitIcon,
  HourglassIcon,
  InboxIcon,
  LayersIcon,
  LogbookIcon,
  MatrixIcon,
  PlusIcon,
  ProgressRing,
  SearchIcon,
  SomedayIcon,
  StarIcon,
  ThemeIcon,
  TrashIcon,
} from "./Icons";

interface SidebarProps {
  activeView: ActiveView;
  onSelectView: (view: ActiveView) => void;
  counts: SidebarCounts;
  structure: StructureSummary;
  dark: boolean;
  onToggleTheme: () => void;
  onChanged: () => void;
  onError?: (msg: string) => void;
  onOpenQuickAdd: () => void;
}

export const Sidebar: React.FC<SidebarProps> = ({
  activeView,
  onSelectView,
  counts,
  structure,
  dark,
  onToggleTheme,
  onChanged,
  onError,
  onOpenQuickAdd,
}) => {
  const [creatingKind, setCreatingKind] = useState<"area" | "project" | null>(null);
  const [newName, setNewName] = useState("");
  const [targetAreaId, setTargetAreaId] = useState<string>("");
  const [searchText, setSearchText] = useState("");
  const searchTimerRef = useRef<number | null>(null);

  useEffect(() => {
    return () => {
      if (searchTimerRef.current !== null) window.clearTimeout(searchTimerRef.current);
    };
  }, []);

  useEffect(() => {
    if (activeView.kind !== "search") {
      if (searchTimerRef.current !== null) {
        window.clearTimeout(searchTimerRef.current);
        searchTimerRef.current = null;
      }
      setSearchText("");
    }
  }, [activeView]);

  const isSelected = (kind: ActiveView["kind"], id?: string) => {
    if (activeView.kind !== kind) return false;
    if (activeView.kind === "area" || activeView.kind === "project") {
      return activeView.id === id;
    }
    return true;
  };

  const handleCreate = async (e: React.FormEvent) => {
    e.preventDefault();
    const trimmed = newName.trim();
    if (!trimmed) return;
    try {
      if (creatingKind === "area") {
        const area = await api.createArea(trimmed);
        onChanged();
        onSelectView({ kind: "area", id: area.id });
      } else if (creatingKind === "project") {
        const project = await api.createProject({
          name: trimmed,
          area_id: targetAreaId || null,
        });
        onChanged();
        onSelectView({ kind: "project", id: project.id });
      }
      setNewName("");
      setCreatingKind(null);
    } catch (err) {
      onError?.(String(err));
    }
  };

  // A subproject whose parent was completed is listed at the top level so it stays reachable.
  const activeIds = new Set(structure.projects.map((p) => p.id));
  const topLevelProjects = structure.projects.filter(
    (p) => !p.parent_project_id || !activeIds.has(p.parent_project_id),
  );
  const childrenOf = (projectId: string) =>
    structure.projects.filter((p) => p.parent_project_id === projectId);
  const standaloneProjects = topLevelProjects.filter((p) => !p.area_id);

  const renderProjectTree = (project: Project, indent = false) => {
    const children = childrenOf(project.id);
    const active = isSelected("project", project.id);
    return (
      <div key={project.id}>
        <button
          type="button"
          onClick={() => onSelectView({ kind: "project", id: project.id })}
          aria-current={active ? "page" : undefined}
          className={`w-full flex items-center gap-2 py-1.5 rounded-md text-left cursor-pointer transition-colors ${
            indent ? "pl-6 pr-2.5" : "px-2.5"
          }`}
          style={{
            backgroundColor: active ? "var(--paper-active)" : "transparent",
            color: active ? "var(--ink)" : "var(--ink-secondary)",
            fontWeight: active ? 500 : 400,
          }}
        >
          <ProgressRing done={project.progress_done} total={project.progress_total} />
          <span className="truncate flex-1 text-[13.5px]">{project.name}</span>
          {project.progress_total > 0 && (
            <span className="text-[11px] tabular" style={{ color: "var(--ink-muted)" }}>
              {project.progress_done}/{project.progress_total}
            </span>
          )}
        </button>

        {children.length > 0 && (
          <div className="ml-4 pl-2 border-l border-[var(--hairline)] space-y-0.5 mt-0.5">
            {children.map((child) => {
              const childActive = isSelected("project", child.id);
              return (
                <button
                  key={child.id}
                  type="button"
                  onClick={() => onSelectView({ kind: "project", id: child.id })}
                  aria-current={childActive ? "page" : undefined}
                  className="w-full flex items-center gap-2 px-2 py-1 rounded-md text-left cursor-pointer transition-colors"
                  style={{
                    backgroundColor: childActive ? "var(--paper-active)" : "transparent",
                    color: childActive ? "var(--ink)" : "var(--ink-secondary)",
                    fontWeight: childActive ? 500 : 400,
                  }}
                >
                  <ProgressRing
                    done={child.progress_done}
                    total={child.progress_total}
                    size={12}
                  />
                  <span className="truncate flex-1 text-[13px]">{child.name}</span>
                </button>
              );
            })}
          </div>
        )}
      </div>
    );
  };

  const navItems: {
    kind:
      | "today"
      | "inbox"
      | "upcoming"
      | "anytime"
      | "someday"
      | "eisenhower"
      | "habits"
      | "focus"
      | "countdowns"
      | "logbook"
      | "trash";
    label: string;
    icon: React.ReactNode;
    count?: number;
    tint?: string;
    dot?: boolean;
  }[] = [
    { kind: "today", label: "Hoje", icon: <StarIcon />, count: counts.today, tint: "var(--p3)" },
    { kind: "inbox", label: "Inbox", icon: <InboxIcon />, count: counts.inbox, tint: "var(--accent)" },
    { kind: "upcoming", label: "Próximos", icon: <CalendarIcon />, count: counts.upcoming },
    { kind: "anytime", label: "Qualquer hora", icon: <LayersIcon />, count: counts.anytime },
    { kind: "someday", label: "Algum dia", icon: <SomedayIcon />, count: counts.someday },
    {
      kind: "eisenhower",
      label: "Eisenhower",
      icon: <MatrixIcon />,
      count: counts.eisenhower_open,
    },
    { kind: "habits", label: "Hábitos", icon: <HabitIcon />, count: counts.habits_due_today },
    { kind: "focus", label: "Foco", icon: <FocusIcon />, dot: counts.active_focus },
    { kind: "countdowns", label: "Countdown", icon: <HourglassIcon />, count: counts.countdowns },
    { kind: "logbook", label: "Registro", icon: <LogbookIcon /> },
    { kind: "trash", label: "Lixeira", icon: <TrashIcon />, count: counts.trash },
  ];

  return (
    <aside
      className="w-[248px] shrink-0 h-full flex flex-col border-r select-none"
      style={{
        backgroundColor: "var(--paper-sidebar)",
        borderColor: "var(--hairline)",
      }}
    >
      {/* Search & Quick Add trigger */}
      <div className="p-3 flex items-center gap-1.5">
        <div
          className="flex-1 flex items-center gap-2 px-2.5 py-1.5 rounded-md border"
          style={{
            backgroundColor: "var(--paper-sheet)",
            borderColor: "var(--hairline)",
          }}
        >
          <SearchIcon className="w-3.5 h-3.5 text-[var(--ink-muted)]" />
          <input
            type="text"
            value={searchText}
            aria-label="Buscar tarefas"
            onChange={(e) => {
              const v = e.target.value;
              setSearchText(v);
              if (searchTimerRef.current !== null) window.clearTimeout(searchTimerRef.current);
              searchTimerRef.current = window.setTimeout(() => {
                if (v.trim()) {
                  onSelectView({ kind: "search", query: v });
                } else if (activeView.kind === "search") {
                  onSelectView({ kind: "today" });
                }
              }, 200);
            }}
            placeholder="Buscar..."
            className="w-full text-xs bg-transparent outline-none placeholder:text-[var(--ink-muted)]"
          />
        </div>
        <button
          type="button"
          onClick={onOpenQuickAdd}
          title="Captura rápida (Ctrl/Cmd+K)"
          className="p-1.5 rounded-md cursor-pointer transition-colors hover:bg-[var(--paper-active)]"
          style={{ color: "var(--accent)" }}
        >
          <PlusIcon className="w-4 h-4" />
        </button>
      </div>

      {/* Primary views */}
      <nav className="px-2 space-y-0.5">
        {navItems.map((item) => {
          const active = isSelected(item.kind);
          return (
            <button
              key={item.kind}
              type="button"
              onClick={() => onSelectView({ kind: item.kind })}
              aria-current={active ? "page" : undefined}
              className="w-full flex items-center gap-2.5 px-2.5 py-1.5 rounded-md text-left cursor-pointer transition-colors"
              style={{
                backgroundColor: active ? "var(--paper-active)" : "transparent",
                color: active ? "var(--ink)" : "var(--ink-secondary)",
                fontWeight: active ? 500 : 400,
              }}
            >
              <span style={{ color: item.tint ?? (active ? "var(--ink)" : "var(--ink-muted)") }}>
                {item.icon}
              </span>
              <span className="flex-1 text-[13.5px]">{item.label}</span>
              {item.dot && (
                <span
                  className="w-2 h-2 rounded-full"
                  style={{ backgroundColor: "var(--accent)" }}
                  title="Sessão em andamento"
                />
              )}
              {item.count !== undefined && item.count > 0 && (
                <span className="text-xs tabular" style={{ color: "var(--ink-muted)" }}>
                  {item.count}
                </span>
              )}
            </button>
          );
        })}
      </nav>

      <div className="my-3 mx-3 border-t" style={{ borderColor: "var(--hairline)" }} />

      {/* Areas & Projects */}
      <div className="flex-1 overflow-y-auto subtle-scroll px-2 space-y-3 pb-4">
        {standaloneProjects.length > 0 && (
          <div className="space-y-0.5">{standaloneProjects.map((p) => renderProjectTree(p))}</div>
        )}

        {structure.areas.map((area) => {
          const areaProjects = topLevelProjects.filter((p) => p.area_id === area.id);
          const areaActive = isSelected("area", area.id);
          return (
            <div key={area.id} className="space-y-0.5">
              <button
                type="button"
                onClick={() => onSelectView({ kind: "area", id: area.id })}
                aria-current={areaActive ? "page" : undefined}
                className="w-full flex items-center gap-2 px-2.5 py-1 rounded-md text-left cursor-pointer transition-colors"
                style={{
                  backgroundColor: areaActive ? "var(--paper-active)" : "transparent",
                  color: "var(--ink)",
                  fontWeight: 600,
                }}
              >
                <span style={{ color: "var(--ink-muted)" }}>
                  <AreaIcon className="w-3.5 h-3.5" />
                </span>
                <span className="truncate flex-1 text-[13px]">{area.name}</span>
              </button>

              {areaProjects.map((proj) => renderProjectTree(proj, true))}
            </div>
          );
        })}

        {creatingKind && (
          <form
            onSubmit={handleCreate}
            className="mx-1 p-2 rounded-md space-y-2 border"
            style={{
              backgroundColor: "var(--paper-sheet)",
              borderColor: "var(--hairline)",
            }}
          >
            <input
              type="text"
              autoFocus
              value={newName}
              onChange={(e) => setNewName(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Escape") setCreatingKind(null);
              }}
              placeholder={creatingKind === "area" ? "Nome da área..." : "Nome do projeto..."}
              className="w-full text-xs bg-transparent outline-none"
            />
            {creatingKind === "project" && structure.areas.length > 0 && (
              <select
                value={targetAreaId}
                onChange={(e) => setTargetAreaId(e.target.value)}
                className="w-full text-xs rounded px-1 py-0.5 border border-[var(--hairline)] bg-transparent"
              >
                <option value="">Sem área</option>
                {structure.areas.map((a) => (
                  <option key={a.id} value={a.id}>
                    {a.name}
                  </option>
                ))}
              </select>
            )}
            <div className="flex justify-end gap-1.5 text-xs">
              <button
                type="button"
                onClick={() => setCreatingKind(null)}
                className="px-2 py-0.5 rounded cursor-pointer"
                style={{ color: "var(--ink-muted)" }}
              >
                Cancelar
              </button>
              <button
                type="submit"
                className="px-2 py-0.5 rounded cursor-pointer"
                style={{ backgroundColor: "var(--accent-bg)", color: "#ffffff" }}
              >
                Criar
              </button>
            </div>
          </form>
        )}
      </div>

      {/* Footer actions */}
      <div
        className="px-3 py-2 border-t flex items-center justify-between text-xs"
        style={{ borderColor: "var(--hairline)", color: "var(--ink-secondary)" }}
      >
        <div className="flex items-center gap-2">
          <button
            type="button"
            onClick={() => {
              setCreatingKind("project");
              setNewName("");
              setTargetAreaId("");
            }}
            className="px-1.5 py-1 rounded cursor-pointer hover:bg-[var(--paper-active)]"
          >
            + Projeto
          </button>
          <button
            type="button"
            onClick={() => {
              setCreatingKind("area");
              setNewName("");
            }}
            className="px-1.5 py-1 rounded cursor-pointer hover:bg-[var(--paper-active)]"
          >
            + Área
          </button>
        </div>
        <button
          type="button"
          onClick={onToggleTheme}
          title={dark ? "Alternar para tema papel claro" : "Alternar para tema grafite escuro"}
          className="p-1.5 rounded cursor-pointer hover:bg-[var(--paper-active)]"
          style={{ color: "var(--ink-muted)" }}
        >
          <ThemeIcon dark={dark} className="w-4 h-4" />
        </button>
      </div>
    </aside>
  );
};
