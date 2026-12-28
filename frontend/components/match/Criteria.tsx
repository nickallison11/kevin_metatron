// Which of the investor's own criteria a startup meets (backend criteria.rs).

import { StateIcon } from "@/components/match/Checks";

export type Criteria = {
  met: number;
  total: number;
  /** "Meets 3 of your 4 criteria" / "You meet 3 of their 4 criteria". */
  text: string;
  /** "3 of 4". */
  short: string;
  items: { key: string; state: "yes" | "no" | "unknown"; text: string }[];
};

export function CriteriaBox({ criteria }: { criteria: Criteria }) {
  return (
    <section className="flex flex-col gap-3 rounded-xl bg-[var(--overlay-4)] p-4">
      <h2 className="text-[15px] font-semibold">{criteria.text}</h2>
      <ul className="flex flex-wrap gap-2">
        {criteria.items.map((i) => (
          <li
            key={i.key}
            className={`inline-flex min-h-8 items-center gap-1.5 rounded-full px-3 py-1 text-[13px] ${
              i.state === "yes" ? "bg-metatron-accent/15 text-[var(--accent-fg)]" : "bg-[var(--overlay-6)] text-[var(--text-muted)]"
            }`}
          >
            <StateIcon kind={i.state === "yes" ? "check" : "missing"} />
            {i.text}
            <span className="sr-only">{i.state === "yes" ? "(met)" : i.state === "no" ? "(not met)" : "(not known)"}</span>
          </li>
        ))}
      </ul>
    </section>
  );
}

/** "3 of 4" for rows and cards, where the full sentence has no room. */
export function CriteriaChip({ criteria, long, big }: { criteria?: Criteria | null; long?: boolean; big?: boolean }) {
  if (!criteria) return null;
  const all = criteria.met === criteria.total;
  return (
    <span
      title={criteria.text}
      aria-label={criteria.text}
      className={`shrink-0 whitespace-nowrap rounded-lg font-mono ${big ? "px-2.5 py-1 text-[13px]" : "px-2 py-0.5 text-xs"} ${
        all ? "bg-[var(--good-bg)] text-[var(--good)]" : "bg-[var(--overlay-6)] text-[var(--text)]"
      }`}
    >
      {long ? criteria.text : `${criteria.short} criteria`}
    </span>
  );
}
