import React from "react";

interface IconProps {
  className?: string;
}

const base = "w-4 h-4 shrink-0";

export const StarIcon: React.FC<IconProps> = ({ className = base }) => (
  <svg viewBox="0 0 20 20" fill="none" stroke="currentColor" strokeWidth="1.5" className={className}>
    <path
      strokeLinecap="round"
      strokeLinejoin="round"
      d="M10 2.6l2.2 4.5 5 .7-3.6 3.5.9 5-4.5-2.4-4.5 2.4.9-5-3.6-3.5 5-.7L10 2.6z"
    />
  </svg>
);

export const InboxIcon: React.FC<IconProps> = ({ className = base }) => (
  <svg viewBox="0 0 20 20" fill="none" stroke="currentColor" strokeWidth="1.5" className={className}>
    <path
      strokeLinecap="round"
      strokeLinejoin="round"
      d="M3 11.5l1.8-6.5h10.4L17 11.5M3 11.5v4a1.5 1.5 0 001.5 1.5h11a1.5 1.5 0 001.5-1.5v-4M3 11.5h4.2l1.2 2h3.2l1.2-2H17"
    />
  </svg>
);

export const CalendarIcon: React.FC<IconProps> = ({ className = base }) => (
  <svg viewBox="0 0 20 20" fill="none" stroke="currentColor" strokeWidth="1.5" className={className}>
    <rect x="3" y="4" width="14" height="13" rx="2" />
    <path strokeLinecap="round" d="M6.5 2.5v3M13.5 2.5v3M3 8.5h14" />
  </svg>
);

export const LayersIcon: React.FC<IconProps> = ({ className = base }) => (
  <svg viewBox="0 0 20 20" fill="none" stroke="currentColor" strokeWidth="1.5" className={className}>
    <path strokeLinecap="round" strokeLinejoin="round" d="M10 3.2L3 7l7 3.8L17 7l-7-3.8z" />
    <path strokeLinecap="round" strokeLinejoin="round" d="M3 10.5L10 14.3l7-3.8M3 14L10 17.5 17 14" />
  </svg>
);

export const SomedayIcon: React.FC<IconProps> = ({ className = base }) => (
  <svg viewBox="0 0 20 20" fill="none" stroke="currentColor" strokeWidth="1.5" className={className}>
    <rect x="3" y="4" width="14" height="3.5" rx="1" />
    <path strokeLinecap="round" strokeLinejoin="round" d="M4.5 7.5v8a1.5 1.5 0 001.5 1.5h8a1.5 1.5 0 001.5-1.5v-8M8 11h4" />
  </svg>
);

export const MatrixIcon: React.FC<IconProps> = ({ className = base }) => (
  <svg viewBox="0 0 20 20" fill="none" stroke="currentColor" strokeWidth="1.5" className={className}>
    <rect x="3" y="3" width="6" height="6" rx="1.2" />
    <rect x="11" y="3" width="6" height="6" rx="1.2" />
    <rect x="3" y="11" width="6" height="6" rx="1.2" />
    <rect x="11" y="11" width="6" height="6" rx="1.2" />
  </svg>
);

export const LogbookIcon: React.FC<IconProps> = ({ className = base }) => (
  <svg viewBox="0 0 20 20" fill="none" stroke="currentColor" strokeWidth="1.5" className={className}>
    <path strokeLinecap="round" strokeLinejoin="round" d="M5 3.5h10a1.5 1.5 0 011.5 1.5v10a1.5 1.5 0 01-1.5 1.5H5A1.5 1.5 0 013.5 15V5A1.5 1.5 0 015 3.5z" />
    <path strokeLinecap="round" strokeLinejoin="round" d="M7.2 10.2l2 2 3.8-4.2" />
  </svg>
);

export const TrashIcon: React.FC<IconProps> = ({ className = base }) => (
  <svg viewBox="0 0 20 20" fill="none" stroke="currentColor" strokeWidth="1.5" className={className}>
    <path strokeLinecap="round" strokeLinejoin="round" d="M4 5.5h12M8 5.5V4a1 1 0 011-1h2a1 1 0 011 1v1.5M5.8 5.5l.7 10.2a1.3 1.3 0 001.3 1.3h4.4a1.3 1.3 0 001.3-1.3l.7-10.2" />
  </svg>
);

export const AreaIcon: React.FC<IconProps> = ({ className = base }) => (
  <svg viewBox="0 0 20 20" fill="none" stroke="currentColor" strokeWidth="1.5" className={className}>
    <path strokeLinecap="round" strokeLinejoin="round" d="M3.5 6.5l6.5-3.5 6.5 3.5v7L10 17l-6.5-3.5v-7z" />
  </svg>
);

export const PlusIcon: React.FC<IconProps> = ({ className = base }) => (
  <svg viewBox="0 0 20 20" fill="none" stroke="currentColor" strokeWidth="1.6" className={className}>
    <path strokeLinecap="round" d="M10 4.5v11M4.5 10h11" />
  </svg>
);

export const CheckIcon: React.FC<IconProps> = ({ className = "w-3 h-3" }) => (
  <svg viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="2.1" className={className}>
    <path strokeLinecap="round" strokeLinejoin="round" d="M3.2 8.4l3.1 3.1 6.5-6.8" />
  </svg>
);

export const FlagIcon: React.FC<IconProps> = ({ className = "w-3.5 h-3.5" }) => (
  <svg viewBox="0 0 20 20" fill="none" stroke="currentColor" strokeWidth="1.5" className={className}>
    <path strokeLinecap="round" strokeLinejoin="round" d="M4.5 3.5v13M4.5 4.2h9.5l-1.8 3.3 1.8 3.3H4.5" />
  </svg>
);

export const RepeatIcon: React.FC<IconProps> = ({ className = "w-3.5 h-3.5" }) => (
  <svg viewBox="0 0 20 20" fill="none" stroke="currentColor" strokeWidth="1.5" className={className}>
    <path strokeLinecap="round" strokeLinejoin="round" d="M4.5 9.5a5.5 5.5 0 019.4-3.8l1.6 1.6M15.5 10.5a5.5 5.5 0 01-9.4 3.8l-1.6-1.6" />
    <path strokeLinecap="round" strokeLinejoin="round" d="M15.5 4.2v3.1h-3.1M4.5 15.8v-3.1h3.1" />
  </svg>
);

export const ClockIcon: React.FC<IconProps> = ({ className = "w-3.5 h-3.5" }) => (
  <svg viewBox="0 0 20 20" fill="none" stroke="currentColor" strokeWidth="1.5" className={className}>
    <circle cx="10" cy="10" r="6.5" />
    <path strokeLinecap="round" strokeLinejoin="round" d="M10 6.5V10l2.4 1.6" />
  </svg>
);

export const SearchIcon: React.FC<IconProps> = ({ className = base }) => (
  <svg viewBox="0 0 20 20" fill="none" stroke="currentColor" strokeWidth="1.5" className={className}>
    <circle cx="9" cy="9" r="5.5" />
    <path strokeLinecap="round" d="M13.2 13.2L16.8 16.8" />
  </svg>
);

export const ThemeIcon: React.FC<{ dark: boolean; className?: string }> = ({
  dark,
  className = base,
}) =>
  dark ? (
    <svg viewBox="0 0 20 20" fill="none" stroke="currentColor" strokeWidth="1.5" className={className}>
      <circle cx="10" cy="10" r="3.6" />
      <path strokeLinecap="round" d="M10 2.8v1.6M10 15.6v1.6M2.8 10h1.6M15.6 10h1.6M4.9 4.9l1.1 1.1M14 14l1.1 1.1M15.1 4.9L14 6M6 14l-1.1 1.1" />
    </svg>
  ) : (
    <svg viewBox="0 0 20 20" fill="none" stroke="currentColor" strokeWidth="1.5" className={className}>
      <path
        strokeLinecap="round"
        strokeLinejoin="round"
        d="M15.8 12.2A6.2 6.2 0 017.8 4.2a6.4 6.4 0 108 8z"
      />
    </svg>
  );

export const ProgressRing: React.FC<{
  done: number;
  total: number;
  size?: number;
}> = ({ done, total, size = 14 }) => {
  const ratio = total > 0 ? Math.min(1, done / total) : 0;
  const r = 5.5;
  const c = 2 * Math.PI * r;
  return (
    <svg width={size} height={size} viewBox="0 0 16 16" className="shrink-0">
      <circle
        cx="8"
        cy="8"
        r={r}
        fill="none"
        stroke="currentColor"
        strokeOpacity="0.28"
        strokeWidth="1.6"
      />
      {ratio > 0 && (
        <circle
          cx="8"
          cy="8"
          r={r}
          fill="none"
          stroke="var(--accent)"
          strokeWidth="1.8"
          strokeDasharray={c}
          strokeDashoffset={c * (1 - ratio)}
          transform="rotate(-90 8 8)"
          strokeLinecap="round"
        />
      )}
    </svg>
  );
};

export const HabitIcon: React.FC<IconProps> = ({ className = base }) => (
  <svg viewBox="0 0 20 20" fill="none" stroke="currentColor" strokeWidth="1.5" className={className}>
    <circle cx="10" cy="10" r="6.5" strokeDasharray="3 2.5" />
    <path strokeLinecap="round" strokeLinejoin="round" d="M7.3 10.2l1.9 1.9 3.6-4" />
  </svg>
);

export const FocusIcon: React.FC<IconProps> = ({ className = base }) => (
  <svg viewBox="0 0 20 20" fill="none" stroke="currentColor" strokeWidth="1.5" className={className}>
    <circle cx="10" cy="11" r="6" />
    <path strokeLinecap="round" d="M8 2.8h4M10 11V8M10 2.8v2.2M14.5 6.5l1.2-1.2" />
  </svg>
);

export const HourglassIcon: React.FC<IconProps> = ({ className = base }) => (
  <svg viewBox="0 0 20 20" fill="none" stroke="currentColor" strokeWidth="1.5" className={className}>
    <path strokeLinecap="round" strokeLinejoin="round" d="M5.5 3.2h9M5.5 16.8h9M6.5 3.2c0 3.4 3.5 4.6 3.5 6.8s-3.5 3.4-3.5 6.8M13.5 3.2c0 3.4-3.5 4.6-3.5 6.8s3.5 3.4 3.5 6.8" />
  </svg>
);

export const PinIcon: React.FC<IconProps> = ({ className = "w-3.5 h-3.5" }) => (
  <svg viewBox="0 0 20 20" fill="none" stroke="currentColor" strokeWidth="1.5" className={className}>
    <path strokeLinecap="round" strokeLinejoin="round" d="M7 3.5h6l-1 4.8 2.2 2.2v1.2H5.8v-1.2L8 8.3 7 3.5zM10 11.7v5" />
  </svg>
);

export const PlayIcon: React.FC<IconProps> = ({ className = "w-3.5 h-3.5" }) => (
  <svg viewBox="0 0 20 20" fill="currentColor" className={className}>
    <path d="M6.4 4.8a.8.8 0 011.2-.68l8.2 5.2a.8.8 0 010 1.36l-8.2 5.2A.8.8 0 016.4 15.2V4.8z" />
  </svg>
);

export const PauseIcon: React.FC<IconProps> = ({ className = "w-3.5 h-3.5" }) => (
  <svg viewBox="0 0 20 20" fill="currentColor" className={className}>
    <rect x="5.5" y="4.5" width="3.2" height="11" rx="0.8" />
    <rect x="11.3" y="4.5" width="3.2" height="11" rx="0.8" />
  </svg>
);

export const StopIcon: React.FC<IconProps> = ({ className = "w-3.5 h-3.5" }) => (
  <svg viewBox="0 0 20 20" fill="currentColor" className={className}>
    <rect x="5.2" y="5.2" width="9.6" height="9.6" rx="1.4" />
  </svg>
);
