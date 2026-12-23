import type { RecurrenceRule } from "./types";

const WEEKDAY_SHORT = ["seg", "ter", "qua", "qui", "sex", "sáb", "dom"];

export function describeRecurrence(rule: RecurrenceRule): string {
  switch (rule.kind) {
    case "daily":
      return "Todo dia";
    case "weekly":
      return rule.weekdays.join() === "1,2,3,4,5"
        ? "Dias úteis"
        : `Toda ${rule.weekdays.map((d) => WEEKDAY_SHORT[d - 1]).join(", ")}`;
    case "monthly_day":
      return `Todo dia ${rule.day} do mês`;
    case "interval_days":
      return rule.days === 1 ? "A cada dia" : `A cada ${rule.days} dias`;
    case "after_completion_days":
      return rule.days === 1 ? "1 dia após concluir" : `${rule.days} dias após concluir`;
  }
}

/** Rules offered in the task sheet, anchored on the task's planned date (or today). */
export function recurrenceOptions(anchorIso: string, current: RecurrenceRule | null): RecurrenceRule[] {
  const [y, m, d] = anchorIso.split("-").map(Number);
  const isoWeekday = new Date(Date.UTC(y, m - 1, d)).getUTCDay() || 7;
  const options: RecurrenceRule[] = [
    { kind: "daily" },
    { kind: "weekly", weekdays: [1, 2, 3, 4, 5] },
    { kind: "weekly", weekdays: [isoWeekday] },
    { kind: "monthly_day", day: d },
    { kind: "after_completion_days", days: 7 },
  ];
  // Rules created by natural language or MCP may not match any preset.
  if (current && !options.some((o) => describeRecurrence(o) === describeRecurrence(current))) {
    options.push(current);
  }
  return options;
}
