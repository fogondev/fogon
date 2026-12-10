import { buildPath, type components, isIssueKey, keys } from "@fogon/fogond-client";
import {
  Button,
  DataTable,
  type DataTableColumn,
  type DateRange,
  DateRangePicker,
  EmptyState,
  formatCost,
  formatCount,
  formatDateRange,
  formatDuration,
  formatTokens,
  IssueLink,
  issueStatusLabel,
  Notice,
  Section,
  SegmentedControl,
  Skeleton,
  StatCard,
  StationAvatar,
  stationName,
} from "@fogon/ui";
import { useQuery } from "@tanstack/react-query";
import { type ReactNode, useState } from "react";
import { useConnectionState, useFogond } from "../../app/connection.tsx";
import { routerLink } from "../../app/links.tsx";
import { periodToRange, rangeToParams } from "./format.ts";
import { TableBlock, useDebounced, Value } from "./shared.tsx";

type Doc = components["schemas"]["StatsDocument"];
type Row = Record<string, unknown>;
type Period = "7d" | "30d" | "custom";

const PERIODS: { value: Period; label: string }[] = [
  { value: "7d", label: "7 days" },
  { value: "30d", label: "30 days" },
  { value: "custom", label: "Custom" },
];

const DAY_MS = 86_400_000;
const NO_DATES: DateRange = { since: null, until: null };

const rows = (v: unknown): Row[] =>
  Array.isArray(v) ? v.filter((r): r is Row => typeof r === "object" && r !== null) : [];
const obj = (v: unknown): Row => (typeof v === "object" && v !== null ? (v as Row) : {});
const text = (v: unknown): string | null => (typeof v === "string" && v !== "" ? v : null);
const strings = (v: unknown): string[] =>
  Array.isArray(v) ? v.filter((s): s is string => typeof s === "string") : [];

/** Today as `YYYY-MM-DD` (UTC, as the period's days are read). */
const todayIso = () => new Date().toISOString().slice(0, 10);

const BILLING: Readonly<Record<string, string>> = { api: "API", subscription: "Subscription" };

/** The stats panel: the `fogon.stats/v1` document of the selected period (default: the last 7 days). */
export function Stats() {
  const client = useFogond();
  const connection = useConnectionState();
  const ready = connection.kind === "connected" && !connection.setupMode;
  const [period, setPeriod] = useState<Period>("7d");
  // The start of a "30 days" period, fixed when it is chosen so the query key stays stable.
  const [sinceThirty, setSinceThirty] = useState("");
  const [custom, setCustom] = useState<DateRange>(NO_DATES);

  // The picker always gives an ordered range, so every custom range is valid; an open one is the default period.
  const wanted: Record<string, string> =
    period === "30d" ? { since: sinceThirty } : period === "custom" ? rangeToParams(custom) : {};
  const params = useDebounced(wanted, 300);

  const query = useQuery({
    queryKey: keys.stats(params),
    queryFn: () => client.get<Doc>(buildPath(["stats"], params)),
    enabled: ready,
  });
  const range =
    query.data === undefined
      ? null
      : periodToRange(obj(query.data.period).since, obj(query.data.period).until);

  return (
    <Section
      title="Stats"
      description={range === null ? undefined : formatDateRange(range, todayIso())}
      actions={
        <>
          {period === "custom" ? (
            <DateRangePicker
              label="Stats period"
              size="sm"
              presets={[]}
              placeholder="Pick the days"
              value={custom}
              onChange={setCustom}
            />
          ) : null}
          <SegmentedControl
            label="Period"
            size="sm"
            value={period}
            options={PERIODS}
            onValueChange={(next) => {
              if (next === "30d") {
                setSinceThirty(new Date(Date.now() - 30 * DAY_MS).toISOString());
              }
              setPeriod(next);
            }}
          />
        </>
      }
    >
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
        <div aria-busy className="@container">
          <div className="grid grid-cols-2 gap-3 @min-[48rem]:grid-cols-4">
            {["runs", "tokens", "cost", "wait"].map((key) => (
              <Skeleton key={key} className="h-20 rounded-card" />
            ))}
          </div>
        </div>
      ) : (
        <Document doc={query.data} />
      )}
    </Section>
  );
}

const GATE_COLUMNS: DataTableColumn<Row>[] = [
  {
    key: "gate",
    header: "Gate",
    cell: (r) => issueStatusLabel(text(r.stage) ?? ""),
    grow: true,
  },
  {
    key: "issues",
    header: "Issues",
    cell: (r) => <Value text={formatCount(r.issues)} />,
    align: "end",
    priority: "medium",
  },
  {
    key: "runs",
    header: "Runs",
    cell: (r) => <Value text={formatCount(r.runs)} />,
    align: "end",
    priority: "medium",
  },
  {
    key: "time",
    header: "Time",
    cell: (r) => <Value text={formatDuration(r.seconds)} />,
    align: "end",
  },
  {
    key: "median",
    header: "Median",
    cell: (r) => <Value text={formatDuration(r.median_seconds)} />,
    align: "end",
  },
  {
    key: "rejections",
    header: "Rejections",
    cell: (r) => <Value text={formatCount(r.rejections)} />,
    align: "end",
    priority: "low",
  },
];

/** Runs, tokens and cost: the closing columns of every "per …" table. */
const SPEND_COLUMNS: DataTableColumn<Row>[] = [
  {
    key: "runs",
    header: "Runs",
    cell: (r) => <Value text={formatCount(r.runs)} />,
    align: "end",
    priority: "medium",
  },
  {
    key: "tokens",
    header: "Tokens",
    cell: (r) => <Value text={formatTokens(r.total_tokens)} />,
    align: "end",
  },
  {
    key: "cost",
    header: "Cost",
    cell: (r) => <Value text={formatCost(r.cost_usd_micros)} />,
    align: "end",
  },
];

const ROLE_COLUMNS: DataTableColumn<Row>[] = [
  {
    key: "role",
    header: "Role",
    cell: (r) => (
      <span className="inline-flex items-center gap-2">
        <StationAvatar station={text(r.role) ?? "unmapped"} size="xs" />
        {stationName(text(r.role))}
      </span>
    ),
    grow: true,
  },
  ...SPEND_COLUMNS,
];

const MODEL_COLUMNS: DataTableColumn<Row>[] = [
  { key: "model", header: "Model", cell: (r) => <Value text={text(r.model)} />, grow: true },
  {
    key: "provider",
    header: "Provider",
    cell: (r) => <Value text={text(r.provider)} />,
    priority: "medium",
  },
  {
    key: "billing",
    header: "Billing",
    cell: (r) => {
      const billing = text(r.billing);
      return <Value text={billing === null ? null : (BILLING[billing] ?? billing)} />;
    },
    priority: "low",
  },
  ...SPEND_COLUMNS,
];

const issueOf = (r: Row) => text(r.issue) ?? text(r.key);

const ISSUE_COLUMNS: DataTableColumn<Row>[] = [
  {
    key: "issue",
    header: "Issue",
    cell: (r) => <IssueLink issueKey={issueOf(r) ?? "—"} />,
    grow: true,
  },
  ...SPEND_COLUMNS,
];

function issueHref(r: Row): string | undefined {
  const key = issueOf(r);
  return key !== null && isIssueKey(key)
    ? `/service?${new URLSearchParams({ issue: key })}`
    : undefined;
}

/** "1 issue", "3 issues"; a dash for a count the daemon does not have. */
function plural(count: unknown, noun: string): string {
  const n = formatCount(count);
  return n === null ? `— ${noun}s` : `${n} ${noun}${count === 1 ? "" : "s"}`;
}

/** A row's key: its name, or its place when the daemon sent none. */
const keyOf = (name: string | null, r: Row, all: Row[]) => name ?? `#${all.indexOf(r)}`;

function Note({ tone, children }: { tone: "warning" | "muted"; children: ReactNode }) {
  return (
    <p
      className={
        tone === "warning" ? "text-label text-status-warning" : "text-label text-ink-muted"
      }
    >
      {children}
    </p>
  );
}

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
  const empty = total.runs === undefined || total.runs === 0;
  const hasWait = typeof wait.seconds === "number" && wait.seconds > 0;
  if (empty && byStage.length === 0 && !hasWait) {
    return (
      <EmptyState
        title="No data for this period"
        description="Pick a longer period, or come back once the brigade has cooked."
      />
    );
  }
  const tokensSplit =
    formatTokens(total.input_tokens) === null || formatTokens(total.output_tokens) === null
      ? undefined
      : `${formatTokens(total.input_tokens)} in · ${formatTokens(total.output_tokens)} out`;
  const waitHint = hasWait
    ? `Median ${formatDuration(wait.median_seconds) ?? "—"} · ${plural(wait.issues, "issue")}`
    : "Nothing waited on you";
  return (
    <div className="flex flex-col gap-6">
      <div className="@container">
        <div className="grid grid-cols-2 gap-3 @min-[48rem]:grid-cols-4">
          <StatCard label="Runs" value={formatCount(total.runs) ?? "—"} />
          <StatCard
            label="Tokens"
            value={formatTokens(total.total_tokens) ?? "—"}
            hint={tokensSplit}
          />
          <StatCard
            label="Cost"
            value={formatCost(total.cost_usd_micros) ?? "—"}
            hint={
              total.cost_complete === false ? (
                <span className="text-status-warning">Some runs have no price</span>
              ) : undefined
            }
          />
          <StatCard
            label="Waited on you"
            value={hasWait ? (formatDuration(wait.seconds) ?? "—") : "—"}
            hint={waitHint}
          />
        </div>
      </div>
      {byStage.length === 0 ? null : (
        <TableBlock title="Time per gate">
          <DataTable
            label="Time per gate"
            columns={GATE_COLUMNS}
            rows={byStage}
            rowKey={(r) => keyOf(text(r.stage), r, byStage)}
          />
        </TableBlock>
      )}
      {byRole.length + byModel.length + byIssue.length === 0 ? null : (
        <div className="@container">
          <div className="grid gap-x-8 gap-y-6 @min-[60rem]:grid-cols-2">
            {byRole.length === 0 ? null : (
              <TableBlock title="Per role">
                <DataTable
                  label="Tokens and cost per role"
                  columns={ROLE_COLUMNS}
                  rows={byRole}
                  rowKey={(r) => keyOf(text(r.role), r, byRole)}
                />
              </TableBlock>
            )}
            {byModel.length === 0 ? null : (
              <TableBlock title="Per model">
                <DataTable
                  label="Tokens and cost per model"
                  columns={MODEL_COLUMNS}
                  rows={byModel}
                  rowKey={(r) => keyOf(`${text(r.provider)}/${text(r.model)}`, r, byModel)}
                />
              </TableBlock>
            )}
            {byIssue.length === 0 ? null : (
              <TableBlock title="Per issue">
                <DataTable
                  label="Tokens and cost per issue"
                  columns={ISSUE_COLUMNS}
                  rows={byIssue}
                  rowKey={(r) => keyOf(issueOf(r), r, byIssue)}
                  rowHref={issueHref}
                  renderLink={routerLink}
                />
              </TableBlock>
            )}
          </div>
        </div>
      )}
      {unpriced.length + subscription.length + incomplete.length === 0 ? null : (
        <div className="flex flex-col gap-1">
          {unpriced.length === 0 ? null : (
            <Note tone="warning">{`No price for: ${unpriced.join(", ")}`}</Note>
          )}
          {subscription.length === 0 ? null : (
            <Note tone="muted">{`Billed by subscription (tokens only): ${subscription.join(", ")}`}</Note>
          )}
          {incomplete.length === 0 ? null : (
            <Note tone="warning">{`Timelines cut short for: ${incomplete.join(", ")}`}</Note>
          )}
        </div>
      )}
    </div>
  );
}
