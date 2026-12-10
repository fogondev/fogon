import { buildPath, type components, keys } from "@fogon/fogond-client";
import { Button, FieldError, Input, Notice, SectionHeading, Skeleton } from "@fogon/ui";
import { useQuery } from "@tanstack/react-query";
import { type ReactNode, useRef, useState } from "react";
import { useConnectionState, useFogond } from "../../app/connection.tsx";
import { dayToInstant, formatCost, formatCount, formatDuration } from "./format.ts";
import { Field, Segmented, useDebounced } from "./shared.tsx";

type Doc = components["schemas"]["StatsDocument"];
type Row = Record<string, unknown>;
type Period = "7d" | "30d" | "custom";

const PERIODS: { value: Period; label: string }[] = [
  { value: "7d", label: "7 days" },
  { value: "30d", label: "30 days" },
  { value: "custom", label: "Custom" },
];

const DAY_MS = 86_400_000;

const rows = (v: unknown): Row[] =>
  Array.isArray(v) ? v.filter((r): r is Row => typeof r === "object" && r !== null) : [];
const obj = (v: unknown): Row => (typeof v === "object" && v !== null ? (v as Row) : {});
const text = (v: unknown): string => (typeof v === "string" ? v : "—");
const strings = (v: unknown): string[] =>
  Array.isArray(v) ? v.filter((s): s is string => typeof s === "string") : [];

/** The stats panel: the `fogon.stats/v1` document of the selected period (default: the last 7 days). */
export function Stats() {
  const client = useFogond();
  const connection = useConnectionState();
  const ready = connection.kind === "connected" && !connection.setupMode;
  const [period, setPeriod] = useState<Period>("7d");
  // The start of a "30 days" period, fixed when it is chosen so the query key stays stable.
  const [sinceThirty, setSinceThirty] = useState("");
  const [from, setFrom] = useState("");
  const [to, setTo] = useState("");

  const customSince = dayToInstant(from);
  const customUntil = dayToInstant(to);
  const rangeError =
    period === "custom" &&
    customSince !== null &&
    customUntil !== null &&
    customUntil <= customSince
      ? "Until must be after Since."
      : null;
  let wanted: Record<string, string> = {};
  if (period === "30d") {
    wanted = { since: sinceThirty };
  } else if (period === "custom" && rangeError === null) {
    wanted = {
      ...(customSince === null ? {} : { since: customSince }),
      ...(customUntil === null ? {} : { until: customUntil }),
    };
  }
  // An invalid range is never sent: the panel keeps the last valid one.
  const lastValid = useRef(wanted);
  const invalid = period === "custom" && rangeError !== null;
  if (!invalid) {
    lastValid.current = wanted;
  }
  const params = useDebounced(invalid ? lastValid.current : wanted, 300);

  const query = useQuery({
    queryKey: keys.stats(params),
    queryFn: () => client.get<Doc>(buildPath(["stats"], params)),
    enabled: ready,
  });
  return (
    <section aria-label="Stats" className="flex flex-col gap-4">
      <div className="flex flex-wrap items-end gap-4">
        <SectionHeading>Stats</SectionHeading>
        <Segmented
          label="Period"
          value={period}
          options={PERIODS}
          onChange={(next) => {
            if (next === "30d") {
              setSinceThirty(new Date(Date.now() - 30 * DAY_MS).toISOString());
            }
            setPeriod(next);
          }}
        />
        {period === "custom" ? (
          <>
            <Field label="Stats since">
              {(p) => (
                <Input {...p} type="date" value={from} onChange={(e) => setFrom(e.target.value)} />
              )}
            </Field>
            <Field label="Stats until">
              {(p) => (
                <Input
                  {...p}
                  type="date"
                  value={to}
                  aria-invalid={rangeError !== null}
                  onChange={(e) => setTo(e.target.value)}
                />
              )}
            </Field>
          </>
        ) : null}
      </div>
      {rangeError === null ? null : <FieldError>{rangeError}</FieldError>}
      {query.isError ? (
        <Notice
          title="The stats failed"
          action={
            <Button size="sm" onClick={() => void query.refetch()}>
              Try again
            </Button>
          }
        >
          Something went wrong reading the stats. The runs above are not affected.
        </Notice>
      ) : query.data === undefined ? (
        <Skeleton className="h-24 w-full" />
      ) : (
        <Document doc={query.data} />
      )}
    </section>
  );
}

function Tile({ label, value, note }: { label: string; value: string; note?: string }) {
  return (
    <div className="flex flex-col gap-1 rounded-card border border-surface-border bg-surface-card p-3">
      <span className="text-label text-ink-muted">{label}</span>
      <span className="text-title font-semibold text-ink-foreground">{value}</span>
      {note === undefined ? null : <span className="text-label text-status-warning">{note}</span>}
    </div>
  );
}

function Table({ label, head, children }: { label: string; head: string[]; children: ReactNode }) {
  return (
    <table aria-label={label} className="w-full text-left text-body-sm">
      <thead className="text-label text-ink-muted">
        <tr>
          {head.map((h) => (
            <th key={h} scope="col" className="py-1 pr-4 font-medium">
              {h}
            </th>
          ))}
        </tr>
      </thead>
      <tbody>{children}</tbody>
    </table>
  );
}

const Cell = ({ children }: { children: ReactNode }) => (
  <td className="py-1 pr-4 text-ink-foreground">{children}</td>
);

function Document({ doc }: { doc: Doc }) {
  const total = obj(doc.total);
  const byRole = rows(doc.by_role);
  const byModel = rows(doc.by_model);
  const byIssue = rows(doc.by_issue);
  const byStage = rows(doc.by_stage);
  const unpriced = strings(doc.unpriced_models);
  const subscription = strings(doc.subscription_providers);
  const incomplete = strings(doc.incomplete_timelines);
  const wait = obj(doc.human_wait);
  const period = obj(doc.period);
  const empty = total.runs === undefined || total.runs === 0;
  const hasWait = typeof wait.seconds === "number" && wait.seconds > 0;
  if (empty && byStage.length === 0 && !hasWait) {
    return <p className="text-body-sm text-ink-muted">No data for this period</p>;
  }
  const costNote = total.cost_complete === false ? "Some runs have no price" : undefined;
  return (
    <div className="flex flex-col gap-4">
      <p className="text-label text-ink-muted">
        {typeof period.since === "string" && typeof period.until === "string"
          ? `${period.since.slice(0, 10)} to ${period.until.slice(0, 10)}`
          : ""}
      </p>
      <div className="grid grid-cols-2 gap-3 md:grid-cols-5">
        <Tile label="Runs" value={formatCount(total.runs)} />
        <Tile label="Input tokens" value={formatCount(total.input_tokens)} />
        <Tile label="Output tokens" value={formatCount(total.output_tokens)} />
        <Tile label="Total tokens" value={formatCount(total.total_tokens)} />
        <Tile label="Cost" value={formatCost(total.cost_usd_micros)} note={costNote} />
      </div>
      {hasWait ? (
        <p className="text-body-sm text-ink-foreground">
          {`Work waited for you ${formatDuration(wait.seconds)} in total across ${formatCount(wait.issues)} issues (median ${formatDuration(wait.median_seconds)}).`}
        </p>
      ) : null}
      {byStage.length === 0 ? null : (
        <Table
          label="Time per gate"
          head={["Gate", "Issues", "Runs", "Time", "Median", "Rejections"]}
        >
          {byStage.map((r) => (
            <tr key={text(r.stage)}>
              <Cell>{text(r.stage)}</Cell>
              <Cell>{formatCount(r.issues)}</Cell>
              <Cell>{formatCount(r.runs)}</Cell>
              <Cell>{formatDuration(r.seconds)}</Cell>
              <Cell>{formatDuration(r.median_seconds)}</Cell>
              <Cell>{formatCount(r.rejections)}</Cell>
            </tr>
          ))}
        </Table>
      )}
      {byRole.length === 0 ? null : (
        <Table label="Tokens and cost per role" head={["Role", "Runs", "Tokens", "Cost"]}>
          {byRole.map((r) => (
            <tr key={text(r.role)}>
              <Cell>{text(r.role)}</Cell>
              <Cell>{formatCount(r.runs)}</Cell>
              <Cell>{formatCount(r.total_tokens)}</Cell>
              <Cell>{formatCost(r.cost_usd_micros)}</Cell>
            </tr>
          ))}
        </Table>
      )}
      {byModel.length === 0 ? null : (
        <Table
          label="Tokens and cost per model"
          head={["Model", "Provider", "Billing", "Runs", "Tokens", "Cost"]}
        >
          {byModel.map((r) => (
            <tr key={`${text(r.provider)}/${text(r.model)}`}>
              <Cell>{text(r.model)}</Cell>
              <Cell>{text(r.provider)}</Cell>
              <Cell>{text(r.billing)}</Cell>
              <Cell>{formatCount(r.runs)}</Cell>
              <Cell>{formatCount(r.total_tokens)}</Cell>
              <Cell>{formatCost(r.cost_usd_micros)}</Cell>
            </tr>
          ))}
        </Table>
      )}
      {byIssue.length === 0 ? null : (
        <Table label="Tokens and cost per issue" head={["Issue", "Runs", "Tokens", "Cost"]}>
          {byIssue.map((r) => (
            <tr key={text(r.issue ?? r.key)}>
              <Cell>{text(r.issue ?? r.key)}</Cell>
              <Cell>{formatCount(r.runs)}</Cell>
              <Cell>{formatCount(r.total_tokens)}</Cell>
              <Cell>{formatCost(r.cost_usd_micros)}</Cell>
            </tr>
          ))}
        </Table>
      )}
      {unpriced.length === 0 ? null : (
        <p className="text-label text-status-warning">{`No price for: ${unpriced.join(", ")}`}</p>
      )}
      {subscription.length === 0 ? null : (
        <p className="text-label text-ink-muted">
          {`Billed by subscription (tokens only): ${subscription.join(", ")}`}
        </p>
      )}
      {incomplete.length === 0 ? null : (
        <p className="text-label text-status-warning">
          {`Timelines cut short for: ${incomplete.join(", ")}`}
        </p>
      )}
    </div>
  );
}
