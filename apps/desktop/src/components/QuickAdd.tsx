import React, { useEffect, useRef, useState } from "react";
import { api } from "../api";
import type {
  ParsedInput,
  Priority,
  Project,
  ScheduleState,
  TokenKind,
  TokenSpan,
} from "../types";
import { PlusIcon } from "./Icons";

interface QuickAddProps {
  placeholder?: string;
  autoFocus?: boolean;
  existingProjects?: Project[];
  defaultScheduleState?: ScheduleState | null;
  defaultPlannedDate?: string | null;
  defaultProjectId?: string | null;
  defaultAreaId?: string | null;
  defaultSectionId?: string | null;
  defaultPriority?: Priority | null;
  onCreated: () => void;
  onError?: (msg: string) => void;
  onClose?: () => void;
}

const tokenStyle: Record<TokenKind, { bg: string; fg: string }> = {
  planned_date: { bg: "var(--accent-soft)", fg: "var(--accent)" },
  time_block: { bg: "var(--accent-soft)", fg: "var(--accent)" },
  deadline: { bg: "var(--p1-soft)", fg: "var(--p1)" },
  recurrence: { bg: "var(--p3-soft)", fg: "var(--p3)" },
  priority: { bg: "var(--p1-soft)", fg: "var(--p1)" },
  project: { bg: "var(--p4-soft)", fg: "var(--ink)" },
  section: { bg: "var(--p4-soft)", fg: "var(--ink-secondary)" },
  tag: { bg: "var(--p4-soft)", fg: "var(--ink-secondary)" },
};

export const QuickAdd: React.FC<QuickAddProps> = ({
  placeholder = "Nova tarefa... ex: Revisar seção 3 amanhã 14h-16h prazo sexta p1 #Mestrado",
  autoFocus = false,
  existingProjects = [],
  defaultScheduleState = null,
  defaultPlannedDate = null,
  defaultProjectId = null,
  defaultAreaId = null,
  defaultSectionId = null,
  defaultPriority = null,
  onCreated,
  onError,
  onClose,
}) => {
  const [text, setText] = useState("");
  const [ignoredRaws, setIgnoredRaws] = useState<string[]>([]);
  const [allowCreateProject, setAllowCreateProject] = useState(false);
  const [parsed, setParsed] = useState<ParsedInput | null>(null);
  const [submitting, setSubmitting] = useState(false);
  const inputRef = useRef<HTMLInputElement>(null);
  const backdropRef = useRef<HTMLDivElement>(null);
  const onErrorRef = useRef(onError);
  onErrorRef.current = onError;

  useEffect(() => {
    if (autoFocus) {
      inputRef.current?.focus();
    }
  }, [autoFocus]);

  useEffect(() => {
    if (!text.trim()) {
      setParsed(null);
      if (ignoredRaws.length > 0) setIgnoredRaws([]);
      setAllowCreateProject(false);
      return;
    }
    let active = true;
    api
      .parseQuickInput(text, ignoredRaws)
      .then((res) => {
        if (active) setParsed(res);
      })
      .catch((err) => {
        if (active) {
          setParsed(null);
          onErrorRef.current?.(String(err));
        }
      });
    return () => {
      active = false;
    };
  }, [text, ignoredRaws]);

  const syncScroll = () => {
    if (backdropRef.current && inputRef.current) {
      backdropRef.current.scrollLeft = inputRef.current.scrollLeft;
    }
  };

  const handleEscapeToken = (span: TokenSpan) => {
    setIgnoredRaws((prev) =>
      prev.some((r) => r.toLowerCase() === span.raw.toLowerCase()) ? prev : [...prev, span.raw],
    );
    inputRef.current?.focus();
  };

  const handleRestoreToken = (raw: string) => {
    setIgnoredRaws((prev) => prev.filter((r) => r.toLowerCase() !== raw.toLowerCase()));
    inputRef.current?.focus();
  };

  const activeParsed = parsed && parsed.raw === text ? parsed : null;

  // Detect whether the `#Project` path in parsed text is new (does not exist yet)
  const parsedProjectPath = activeParsed?.project_path ?? null;
  const projectIsMissing = (() => {
    if (!parsedProjectPath || parsedProjectPath.length === 0) return false;
    if (existingProjects.length === 0) return true;
    const first = parsedProjectPath[0].toLowerCase();
    const top = existingProjects.find(
      (p) => !p.parent_project_id && p.name.toLowerCase() === first,
    );
    if (parsedProjectPath.length === 1) {
      return !top && !existingProjects.some((p) => p.name.toLowerCase() === first);
    }
    if (!top) return true;
    const second = parsedProjectPath[1].toLowerCase();
    return !existingProjects.some(
      (p) => p.parent_project_id === top.id && p.name.toLowerCase() === second,
    );
  })();

  const handleSubmit = async (e?: React.FormEvent) => {
    e?.preventDefault();
    if (!text.trim() || submitting) return;
    setSubmitting(true);
    try {
      await api.quickAddTask({
        text,
        ignoredRaws,
        createMissingProjects: allowCreateProject,
        defaultScheduleState,
        defaultPlannedDate,
        defaultProjectId,
        defaultAreaId,
        defaultSectionId,
        defaultPriority,
      });
      setText("");
      setIgnoredRaws([]);
      setAllowCreateProject(false);
      setParsed(null);
      onCreated();
      onClose?.();
    } catch (err) {
      onError?.(String(err));
    } finally {
      setSubmitting(false);
    }
  };

  const renderHighlightedBackdrop = () => {
    if (!activeParsed || activeParsed.spans.length === 0) {
      return <span>{text}</span>;
    }
    const nodes: React.ReactNode[] = [];
    let cursor = 0;
    for (const span of activeParsed.spans) {
      if (span.utf16_start > cursor) {
        nodes.push(<span key={`t-${cursor}`}>{text.slice(cursor, span.utf16_start)}</span>);
      }
      const st = tokenStyle[span.kind];
      nodes.push(
        <mark
          key={`s-${span.start}`}
          style={{
            backgroundColor: st.bg,
            color: "transparent",
            borderRadius: "4px",
            padding: "1px 0",
          }}
        >
          {text.slice(span.utf16_start, span.utf16_end)}
        </mark>,
      );
      cursor = span.utf16_end;
    }
    if (cursor < text.length) {
      nodes.push(<span key={`tail-${cursor}`}>{text.slice(cursor)}</span>);
    }
    return nodes;
  };

  const showFooter =
    (activeParsed && activeParsed.spans.length > 0) || ignoredRaws.length > 0 || projectIsMissing;

  return (
    <form
      onSubmit={handleSubmit}
      className="rounded-lg transition-colors"
      style={{
        backgroundColor: "var(--paper-sheet)",
        border: "1px solid var(--hairline)",
      }}
    >
      <div className="flex items-center gap-2.5 px-3 py-2">
        <span style={{ color: "var(--ink-muted)" }}>
          <PlusIcon className="w-4 h-4" />
        </span>

        <div className="relative flex-1 min-w-0">
          <div
            ref={backdropRef}
            aria-hidden
            className="pointer-events-none whitespace-pre overflow-hidden text-transparent select-none"
            style={{ lineHeight: "1.5", minHeight: "1.5em" }}
          >
            {renderHighlightedBackdrop()}
          </div>
          <input
            ref={inputRef}
            type="text"
            value={text}
            onChange={(e) => {
              const v = e.target.value;
              setText(v);
              if (v === "") {
                setIgnoredRaws([]);
                setAllowCreateProject(false);
              }
              requestAnimationFrame(syncScroll);
            }}
            onScroll={syncScroll}
            onKeyUp={syncScroll}
            onKeyDown={(e) => {
              if (e.key === "Escape") {
                if (text) {
                  // First Escape only clears the text; keep the global handler from closing the palette.
                  e.stopPropagation();
                  setText("");
                  setIgnoredRaws([]);
                  setAllowCreateProject(false);
                } else {
                  onClose?.();
                }
              }
            }}
            placeholder={placeholder}
            aria-label="Captura rápida de tarefa"
            className="absolute inset-0 w-full bg-transparent outline-none placeholder:text-[var(--ink-faint)]"
            style={{ color: "var(--ink)" }}
          />
        </div>

        {text.trim() && (
          <button
            type="submit"
            disabled={submitting}
            className="px-2.5 py-1 text-xs font-medium rounded-md cursor-pointer transition-opacity disabled:opacity-50"
            style={{
              backgroundColor: "var(--accent-bg)",
              color: "#ffffff",
            }}
          >
            Adicionar
          </button>
        )}
      </div>

      {showFooter && (
        <div
          className="flex flex-wrap items-center gap-1.5 px-3 pb-2 pt-1.5 border-t"
          style={{ borderColor: "var(--hairline)" }}
        >
          {activeParsed?.spans.map((span) => {
            const st = tokenStyle[span.kind];
            return (
              <button
                key={`${span.start}-${span.kind}`}
                type="button"
                title="Clique para manter como texto literal"
                onClick={() => handleEscapeToken(span)}
                className="text-xs px-2 py-0.5 rounded cursor-pointer hover:opacity-80 tabular"
                style={{ backgroundColor: st.bg, color: st.fg }}
              >
                {span.label}
              </button>
            );
          })}

          {ignoredRaws.map((raw) => (
            <button
              key={`ign-${raw}`}
              type="button"
              title="Mantido como texto literal (clique para reativar)"
              onClick={() => handleRestoreToken(raw)}
              className="text-xs px-2 py-0.5 rounded cursor-pointer line-through opacity-75"
              style={{
                backgroundColor: "var(--p4-soft)",
                color: "var(--ink-muted)",
              }}
            >
              {raw}
            </button>
          ))}

          {projectIsMissing && parsedProjectPath && (
            <button
              type="button"
              onClick={() => setAllowCreateProject((v) => !v)}
              className="text-xs px-2 py-0.5 rounded border cursor-pointer"
              style={{
                borderColor: allowCreateProject ? "var(--accent)" : "var(--p3)",
                backgroundColor: allowCreateProject ? "var(--accent-soft)" : "var(--p3-soft)",
                color: allowCreateProject ? "var(--accent)" : "var(--p3)",
              }}
            >
              {allowCreateProject
                ? `Criará #${parsedProjectPath.join("/")}`
                : `Projeto novo: criar #${parsedProjectPath.join("/")}?`}
            </button>
          )}

          <span className="text-[11px] ml-auto" style={{ color: "var(--ink-muted)" }}>
            Clique em um marcador para manter literal
          </span>
        </div>
      )}
    </form>
  );
};
