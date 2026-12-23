import React, { useEffect, useRef, useState } from "react";

interface EditableNameProps {
  value: string;
  label: string;
  className?: string;
  style?: React.CSSProperties;
  /** Resolves to false when the change was rejected, so the field returns to the saved name. */
  onSave: (name: string) => Promise<boolean>;
}

/** Heading that can be renamed in place: Enter or blur saves, Escape reverts. */
export const EditableName: React.FC<EditableNameProps> = ({
  value,
  label,
  className = "",
  style,
  onSave,
}) => {
  const [draft, setDraft] = useState(value);
  const canceled = useRef(false);

  useEffect(() => setDraft(value), [value]);

  const commit = async () => {
    const next = draft.trim();
    if (canceled.current || !next || next === value) {
      canceled.current = false;
      setDraft(value);
      return;
    }
    if (!(await onSave(next))) setDraft(value);
  };

  return (
    <input
      type="text"
      value={draft}
      aria-label={label}
      title={draft}
      onChange={(e) => setDraft(e.target.value)}
      onBlur={() => void commit()}
      onKeyDown={(e) => {
        if (e.key === "Enter") e.currentTarget.blur();
        if (e.key === "Escape") {
          canceled.current = true;
          e.currentTarget.blur();
        }
      }}
      className={`min-w-0 bg-transparent rounded text-ellipsis hover:bg-[var(--paper-hover)] focus:bg-transparent ${className}`}
      style={style}
    />
  );
};

interface ConfirmButtonProps {
  label: string;
  onConfirm: () => void;
  danger?: boolean;
}

export const ConfirmButton: React.FC<ConfirmButtonProps> = ({ label, onConfirm, danger = true }) => {
  const [asking, setAsking] = useState(false);

  if (!asking) {
    return (
      <button
        type="button"
        onClick={() => setAsking(true)}
        className="text-xs px-2 py-0.5 rounded cursor-pointer hover:bg-[var(--p1-soft)]"
        style={{ color: danger ? "var(--p1)" : "var(--ink-muted)" }}
      >
        {label}
      </button>
    );
  }
  return (
    <span
      className="inline-flex items-center gap-1.5 text-xs"
      onKeyDown={(e) => {
        if (e.key === "Escape") setAsking(false);
      }}
    >
      <button
        type="button"
        autoFocus
        onClick={() => {
          setAsking(false);
          onConfirm();
        }}
        className="px-2 py-0.5 rounded font-medium cursor-pointer"
        style={{ backgroundColor: "var(--danger-bg)", color: "#ffffff" }}
      >
        Confirmar
      </button>
      <button
        type="button"
        onClick={() => setAsking(false)}
        className="px-1.5 py-0.5 rounded cursor-pointer"
        style={{ color: "var(--ink-muted)" }}
      >
        Cancelar
      </button>
    </span>
  );
};
