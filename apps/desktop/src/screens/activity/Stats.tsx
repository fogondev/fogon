import { buildPath, type components, isIssueKey, keys } from "@fogon/fogond-client";
import {
  Button,
  billingLabel,
  CellValue,
  DataTable,
  type DataTableColumn,
  type DateRange,
  DateRangePicker,
  EmptyState,
  formatCost,
  formatCount,
  formatDateRange,
  formatTokens,
  InlineWarning,
  IssueLink,
  MISSING,
  Notice,
  Section,
  SegmentedControl,
  Skeleton,
  StatCard,
} from "@fogon/ui";
import { useQuery } from "@tanstack/react-query";
import { useState } from "react";
import { useConnectionState, useFogond } from "../../app/connection.tsx";
import { routerLink } from "../../app/links.tsx";
import { periodToRange, rangeToParams } from "./format.ts";
import { useDebounced } from "./shared.tsx";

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

/** The stats panel: the `fogon.stats/v2` document of the selected period (default: the last 7 days). */
export function Stats({ project }: { project: string | null }) {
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
  const params = useDebounced(project === null ? wanted : { ...wanted, project }, 300);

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
            {["runs", "tokens", "cost"].map((key) => (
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

/** Runs, tokens and cost: the closing columns of every "per …" table. */
const SPEND_COLUMNS: DataTableColumn<Row>[] = [
  {
    key: "runs",
    header: "Runs",
    cell: (r) => <CellValue value={formatCount(r.runs)} />,
    align: "end",
    priority: "medium",
  },
  {
    key: "tokens",
    header: "Tokens",
    cell: (r) => <CellValue value={formatTokens(r.total_tokens)} />,
    align: "end",
  },
  {
    key: "cost",
    header: "Cost",
    cell: (r) => <CellValue value={formatCost(r.cost_usd_micros)} />,
    align: "end",
  },
];

const PROJECT_COLUMNS: DataTableColumn<Row>[] = [
  {
    key: "project",
    header: "Project",
    cell: (r) => (
      <span className="inline-flex items-center gap-2">{text(r.project) ?? MISSING}</span>
    ),
    grow: true,
  },
  ...SPEND_COLUMNS,
];

const MODEL_COLUMNS: DataTableColumn<Row>[] = [
  { key: "model", header: "Model", cell: (r) => <CellValue value={text(r.model)} />, grow: true },
  {
    key: "provider",
    header: "Provider",
    cell: (r) => <CellValue value={text(r.provider)} />,
    priority: "medium",
  },
  {
    key: "billing",
    header: "Billing",
    cell: (r) => {
      const billing = text(r.billing);
      return <CellValue value={billing === null ? null : billingLabel(billing)} />;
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
    cell: (r) => <IssueLink issueKey={issueOf(r) ?? MISSING} />,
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

/** A row's key: its name, or its place when the daemon sent none. */
const keyOf = (name: string | null, r: Row, all: Row[]) => name ?? `#${all.indexOf(r)}`;

function Document({ doc }: { doc: Doc }) {
  const total = obj(doc.total);
  const byProject = rows(doc.by_project);
  const byModel = rows(doc.by_model);
  const byIssue = rows(doc.by_issue);
  const unpriced = strings(doc.unpriced_models);
  const subscription = strings(doc.subscription_providers);
  const empty = total.runs === undefined || total.runs === 0;
  if (empty) {
    return (
      <EmptyState
        title="No data for this period"
        description="Pick a longer period, or come back once the agent has cooked."
      />
    );
  }
  const tokensSplit =
    formatTokens(total.input_tokens) === null || formatTokens(total.output_tokens) === null
      ? undefined
      : `${formatTokens(total.input_tokens)} in · ${formatTokens(total.output_tokens)} out`;
  return (
    <div className="flex flex-col gap-6">
      <div className="@container">
        <div className="grid grid-cols-2 gap-3 @min-[48rem]:grid-cols-3">
          <StatCard label="Runs" value={formatCount(total.runs) ?? MISSING} />
          <StatCard
            label="Tokens"
            value={formatTokens(total.total_tokens) ?? MISSING}
            hint={tokensSplit}
          />
          <StatCard
            label="Cost"
            value={formatCost(total.cost_usd_micros) ?? MISSING}
            hint={
              total.cost_complete === false ? (
                <span className="text-status-warning">Some runs have no price</span>
              ) : undefined
            }
          />
        </div>
      </div>
      {byProject.length + byModel.length + byIssue.length === 0 ? null : (
        <div className="@container">
          <div className="grid gap-x-8 gap-y-6 @min-[60rem]:grid-cols-2">
            {byProject.length < 2 ? null : (
              <DataTable
                surface="card"
                title="Per project"
                label="Tokens and cost per project"
                columns={PROJECT_COLUMNS}
                rows={byProject}
                rowKey={(r) => keyOf(text(r.project), r, byProject)}
              />
            )}
            {byModel.length === 0 ? null : (
              <DataTable
                surface="card"
                title="Per model"
                label="Tokens and cost per model"
                columns={MODEL_COLUMNS}
                rows={byModel}
                rowKey={(r) => keyOf(`${text(r.provider)}/${text(r.model)}`, r, byModel)}
              />
            )}
            {byIssue.length === 0 ? null : (
              <DataTable
                surface="card"
                title="Per issue"
                label="Tokens and cost per issue"
                columns={ISSUE_COLUMNS}
                rows={byIssue}
                rowKey={(r) => keyOf(issueOf(r), r, byIssue)}
                rowHref={issueHref}
                renderLink={routerLink}
              />
            )}
          </div>
        </div>
      )}
      {unpriced.length + subscription.length === 0 ? null : (
        <div className="flex flex-col gap-1">
          {unpriced.length === 0 ? null : (
            <InlineWarning size="sm">{`No price for: ${unpriced.join(", ")}`}</InlineWarning>
          )}
          {subscription.length === 0 ? null : (
            <p className="text-body-sm text-ink-muted">{`Billed by subscription (tokens only): ${subscription.join(", ")}`}</p>
          )}
        </div>
      )}
    </div>
  );
}
