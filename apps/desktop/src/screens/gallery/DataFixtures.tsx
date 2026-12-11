import {
  AVATAR_SIZES,
  Button,
  billingLabel,
  Card,
  CellValue,
  CodeSnippet,
  checkStateLabel,
  ciLabel,
  criterionLabel,
  DataTable,
  type DataTableColumn,
  Disclosure,
  EmptyState,
  formatCost,
  formatDuration,
  formatTokens,
  githubProblem,
  IssueLink,
  issueStatusLabel,
  Kbd,
  KeyValue,
  List,
  ListGroup,
  ListRow,
  ListSkeleton,
  Menu,
  Monogram,
  mergeabilityLabel,
  mergeLabel,
  problemKindLabel,
  prStateLabel,
  pullRequests,
  refusalReasonLabel,
  reviewLabel,
  runStatus,
  Sheet,
  SheetTrigger,
  StatCard,
  StationAvatar,
  StatusBadge,
  StatusDot,
  safeHttpsUrl,
  stationName,
  Timeline,
  Timestamp,
  verdictLabel,
} from "@fogon/ui";
import { STATUS_KEYS } from "@fogon/ui-tokens/status";
import { Archive, Copy, FilePen, GitBranch, MessageSquare, Terminal } from "lucide-react";
import { type ReactNode, useState } from "react";

/** Whether a fixture is shown alone (overlays open by themselves then, and stay closed in the full page). */
export interface FixtureContext {
  alone: boolean;
}

/** The gallery's clock and zone: fixed, so the relative times and their captures never change. */
export const NOW = "2026-12-10T17:00:00Z";
export const ZONE = "UTC";

/** `minutes` before the gallery's clock, as the daemon sends it. */
export function minutesAgo(minutes: number): string {
  return new Date(Date.parse(NOW) - minutes * 60_000).toISOString();
}

function Pair({ raw, shown }: { raw: string; shown: ReactNode }) {
  return (
    <>
      <dt className="font-mono text-label text-ink-faint">{raw}</dt>
      <dd className="text-body-sm text-ink-foreground tabular-nums">{shown}</dd>
    </>
  );
}

/** What the gallery says for an address `safeHttpsUrl` refuses. */
const MISSING_URL = "refused (null)";

/** The five stations and two the kit has no color for. */
export const GALLERY_STATIONS = [
  "chief-of-staff",
  "architect",
  "developer",
  "devops",
  "ciso",
  "qa",
  "release-manager",
] as const;

/** A brigade of six in every state, for the list's motion budget. */
const LIST_OF_SIX = [
  {
    agent: "chief-of-staff",
    role: "chief-of-staff",
    state: "waiting",
    note: "Asks you about FOGO-4",
  },
  { agent: "developer", role: "developer", state: "cooking", note: "FOGO-2 · Landing hero" },
  { agent: "qa", role: "qa", state: "idle", note: "Nothing on the burner" },
  { agent: "ci-gate", role: "devops", state: "blocked", note: "FOGO-7 · waiting on a runner" },
  { agent: "dev-back", role: "developer", state: "failed", note: "FOGO-9 · the run stopped" },
  { agent: "reviewer", role: "qa", state: "done", note: "FOGO-1 · approved" },
] as const;

/** Issues on the service board, as the gallery's rows show them. */
const RAIL = [
  {
    key: "FOGO-4",
    title: "Waitlist confirmation email copy",
    station: "chief-of-staff",
    waited: 12,
  },
  { key: "FOGO-5", title: "Deploy preview for every pull request", station: "devops", waited: 95 },
  {
    key: "FOGO-6",
    title: "Rate-limit the waitlist API per address so a burst of signups cannot flood it",
    station: "architect",
    waited: 1440 * 2,
  },
] as const;

const BURNERS = [
  {
    station: "developer",
    status: "cooking",
    issue: "FOGO-2",
    title: "Landing page hero",
    since: 40,
  },
  { station: "ciso", status: "cooking", issue: "FOGO-3", title: "Security review", since: 7 },
  { station: "chief-of-staff", status: "waiting", issue: "FOGO-1", title: "Pricing", since: 180 },
  { station: "architect", status: "idle", issue: null, title: null, since: null },
] as const;

interface GalleryRun {
  id: string;
  status: string;
  issue: string;
  title: string;
  station: string;
  started: number;
  seconds: number | null;
  tokens: number | null;
  micros: number | null;
}

const RUNS: GalleryRun[] = [
  {
    id: "41",
    status: "running",
    issue: "FOGO-2",
    title: "Landing page hero and pricing copy",
    station: "developer",
    started: 40,
    seconds: null,
    tokens: 99_400,
    micros: 1_355_100,
  },
  {
    id: "40",
    status: "waiting_on_you",
    issue: "FOGO-1",
    title: "Pricing page",
    station: "chief-of-staff",
    started: 180,
    seconds: 744,
    tokens: 12_000,
    micros: 214_000,
  },
  {
    id: "39",
    status: "completed",
    issue: "FOGO-3",
    title: "Security review of the waitlist API",
    station: "ciso",
    started: 1440,
    seconds: 1_872,
    tokens: 1_250_000,
    micros: 9_871_000,
  },
  {
    id: "38",
    status: "failed",
    issue: "FOGO-5",
    title: "Deploy preview for every pull request",
    station: "unmapped",
    started: 4 * 1440,
    seconds: 45,
    tokens: null,
    micros: null,
  },
];

const RUN_COLUMNS: DataTableColumn<GalleryRun>[] = [
  {
    key: "status",
    header: "Status",
    cell: (run) => <StatusBadge status={runStatus(run.status)} size="sm" />,
    width: "w-36",
  },
  {
    key: "issue",
    header: "Issue",
    cell: (run) => <IssueLink issueKey={run.issue} title={run.title} />,
    grow: true,
    sortValue: (run) => run.issue,
  },
  {
    key: "station",
    header: "Station",
    cell: (run) => (
      <span className="inline-flex items-center gap-2">
        <StationAvatar station={run.station} size="sm" />
        {stationName(run.station)}
      </span>
    ),
    priority: "medium",
  },
  {
    key: "started",
    header: "Started",
    cell: (run) => <Timestamp at={minutesAgo(run.started)} now={NOW} timeZone={ZONE} />,
    align: "end",
    sortValue: (run) => -run.started,
  },
  {
    key: "duration",
    header: "Duration",
    cell: (run) => formatDuration(run.seconds),
    align: "end",
    priority: "low",
    sortValue: (run) => run.seconds,
  },
  {
    key: "tokens",
    header: "Tokens",
    cell: (run) => formatTokens(run.tokens),
    align: "end",
    priority: "low",
    sortValue: (run) => run.tokens,
  },
  {
    key: "cost",
    header: "Cost",
    cell: (run) => formatCost(run.micros),
    align: "end",
    priority: "medium",
    sortValue: (run) => run.micros,
  },
];

function StationPicker() {
  const [value, setValue] = useState("developer");
  return (
    <List label="Stations" value={value} onValueChange={setValue} className="max-w-xs">
      {GALLERY_STATIONS.slice(0, 5).map((station) => (
        <ListRow
          key={station}
          value={station}
          title={stationName(station)}
          leading={<StationAvatar station={station} size="sm" />}
          disabled={station === "devops"}
        />
      ))}
    </List>
  );
}

/** The data and display components of `packages/ui`, one fixture each. */
export const DATA_FIXTURES: Record<string, (context: FixtureContext) => ReactNode> = {
  timestamp: () => (
    <dl className="grid max-w-md grid-cols-[10rem_1fr] gap-x-4 gap-y-2">
      <Pair raw="40 s ago" shown={<Timestamp at={minutesAgo(0.66)} now={NOW} timeZone={ZONE} />} />
      <Pair raw="5 min ago" shown={<Timestamp at={minutesAgo(5)} now={NOW} timeZone={ZONE} />} />
      <Pair raw="3 h ago" shown={<Timestamp at={minutesAgo(180)} now={NOW} timeZone={ZONE} />} />
      <Pair
        raw="2 days ago"
        shown={<Timestamp at={minutesAgo(2 * 1440)} now={NOW} timeZone={ZONE} />}
      />
      <Pair
        raw="9 days ago"
        shown={<Timestamp at={minutesAgo(9 * 1440)} now={NOW} timeZone={ZONE} />}
      />
      <Pair
        raw='format="time"'
        shown={<Timestamp at={minutesAgo(5)} format="time" timeZone={ZONE} />}
      />
      <Pair
        raw='format="datetime"'
        shown={<Timestamp at={minutesAgo(5)} format="datetime" timeZone={ZONE} />}
      />
    </dl>
  ),
  "status-badge": () => (
    <div className="flex flex-col gap-3">
      <div className="flex flex-wrap items-center gap-2">
        {STATUS_KEYS.map((status) => (
          <StatusBadge key={status} status={status} />
        ))}
      </div>
      <div className="flex flex-wrap items-center gap-2">
        {STATUS_KEYS.map((status) => (
          <StatusBadge key={status} status={status} size="sm" />
        ))}
      </div>
      <div className="flex flex-wrap items-center gap-2">
        <StatusBadge status="cooking" size="sm" label={issueStatusLabel("in_dev")} />
        <StatusBadge status="waiting" size="sm" label={issueStatusLabel("ready_for_human")} />
      </div>
    </div>
  ),
  "status-dot": () => (
    <div className="flex flex-wrap items-center gap-5">
      {STATUS_KEYS.map((status) => (
        <span key={status} className="inline-flex items-center gap-2 text-body text-ink-muted">
          <StatusDot status={status} decorative />
          {status}
        </span>
      ))}
    </div>
  ),
  "station-avatar": () => (
    <div className="flex flex-col gap-5">
      {(["character", "initials"] as const).map((variant) => (
        <div key={variant} className="flex flex-wrap items-center gap-3">
          {GALLERY_STATIONS.map((station) => (
            <StationAvatar
              key={station}
              station={station}
              variant={variant}
              size="lg"
              label={stationName(station)}
            />
          ))}
          <StationAvatar
            station="devops"
            agent="ci-gate"
            variant={variant}
            size="lg"
            label="CI gate"
          />
        </div>
      ))}
      <div className="flex flex-wrap items-end gap-3">
        {AVATAR_SIZES.map((size) => (
          <StationAvatar key={size} station="developer" size={size} state="cooking" />
        ))}
        <StationAvatar station="chief-of-staff" size="lg" state="waiting" status="waiting" />
        <StationAvatar station="qa" size="hero" variant="bare" state="done" />
      </div>
      {/* The motion budget in a list: six stations, and only the cooking and waiting ones move. */}
      <Card padding="list" className="max-w-xl">
        <List label="Six stations">
          {LIST_OF_SIX.map((row) => (
            <ListRow
              key={row.agent}
              leading={
                <StationAvatar station={row.role} agent={row.agent} state={row.state} size="lg" />
              }
              title={stationName(row.agent)}
              description={row.note}
              trailing={<StatusBadge status={row.state} size="sm" />}
            />
          ))}
        </List>
      </Card>
      <ul className="flex max-w-xs flex-col gap-2">
        {GALLERY_STATIONS.slice(0, 5).map((station) => (
          <li key={station} className="flex items-center gap-2 text-body text-ink-foreground">
            <StationAvatar station={station} size="xs" />
            {stationName(station)}
          </li>
        ))}
      </ul>
    </div>
  ),
  monogram: () => (
    <div className="flex flex-wrap items-center gap-3">
      <Monogram name="fogon" active />
      <Monogram name="fogon.dev" />
      <Monogram name="kitchen-sink" size="sm" />
      <Monogram name="Waitlist" size="default" />
      <Monogram name="api" size="lg" label="Project api" />
    </div>
  ),
  "issue-link": () => (
    <div className="flex max-w-sm flex-col gap-2 text-body">
      <IssueLink issueKey="FOGO-2" title="Landing page hero and pricing copy" href="#issue" />
      <IssueLink
        issueKey="FOGO-153"
        title="The waitlist API answers 429 when a burst of signups arrives at once from one address"
        href="#issue"
      />
      <IssueLink issueKey="FOGO-7" href="#issue" />
      <IssueLink issueKey="FOGO-9" title="Plain text, no link" />
      <div className="max-w-60 text-body-lg font-semibold">
        <IssueLink
          issueKey="FOGO-1"
          title="Landing page hero and pricing copy for the waitlist"
          wrap
        />
      </div>
    </div>
  ),
  kbd: () => (
    <div className="flex flex-wrap items-center gap-4 text-body text-ink-muted">
      <span className="inline-flex items-center gap-2">
        Search <Kbd keys={["⌘", "K"]} label="Command K" />
      </span>
      <span className="inline-flex items-center gap-2">
        Close <Kbd keys={["Esc"]} />
      </span>
      <span className="inline-flex items-center gap-2">
        New line <Kbd keys={["Shift", "Enter"]} />
      </span>
      <span className="inline-flex items-center gap-2">
        Collapse the sidebar <Kbd keys={["⌘", "\\"]} label="Command backslash" />
      </span>
    </div>
  ),
  list: () => (
    <div className="grid max-w-4xl grid-cols-1 gap-8 medium:grid-cols-2">
      <List label="The rail">
        <ListGroup title="The rail" count={RAIL.length}>
          {RAIL.map((issue, index) => (
            <ListRow
              key={issue.key}
              href={`#${issue.key}`}
              selected={index === 1}
              leading={<StationAvatar station={issue.station} size="sm" />}
              title={<IssueLink issueKey={issue.key} title={issue.title} />}
              trailing={<Timestamp at={minutesAgo(issue.waited)} now={NOW} timeZone={ZONE} />}
              actions={
                <Button size="xs" variant="ghost">
                  Pass
                </Button>
              }
            />
          ))}
        </ListGroup>
        <ListGroup title="On the burners" count={BURNERS.length}>
          {BURNERS.map((burner) => (
            <ListRow
              key={burner.station}
              href={`#${burner.station}`}
              leading={<StationAvatar station={burner.station} size="lg" />}
              title={stationName(burner.station)}
              description={
                burner.issue === null
                  ? "Nothing on the burner"
                  : `${burner.issue} · ${burner.title}`
              }
              trailing={
                <>
                  {burner.since !== null && (
                    <Timestamp at={minutesAgo(burner.since)} now={NOW} timeZone={ZONE} />
                  )}
                  <StatusBadge status={burner.status} size="sm" />
                </>
              }
            />
          ))}
        </ListGroup>
      </List>
      <div className="flex flex-col gap-8">
        <List label="The brigade">
          {GALLERY_STATIONS.slice(0, 3).map((station) => (
            <ListRow
              key={station}
              href={`#${station}`}
              chevron
              leading={<StationAvatar station={station} />}
              title={stationName(station)}
              description="claude-code · host"
            />
          ))}
        </List>
        <StationPicker />
      </div>
    </div>
  ),
  "list-skeleton": () => (
    <div className="grid max-w-3xl grid-cols-2 gap-8">
      <ListSkeleton label="The rail" rows={3} leading />
      <ListSkeleton label="On the burners" rows={3} twoLine leading />
    </div>
  ),
  "data-table": () => (
    <div className="flex flex-col gap-8">
      <DataTable
        surface="card"
        label="Runs"
        columns={RUN_COLUMNS}
        rows={RUNS}
        rowKey={(run) => run.id}
        rowHref={(run) => `#run-${run.id}`}
        linkColumn="issue"
        selectedKey="40"
        defaultSort={{ key: "started", direction: "descending" }}
      />
      <div className="max-w-md rounded-card border border-dashed border-surface-border p-2">
        <p className="mb-2 px-1 text-label text-ink-faint">
          A 28rem container: medium and low columns hide
        </p>
        <DataTable
          label="Runs, narrow"
          columns={RUN_COLUMNS}
          rows={RUNS}
          rowKey={(run) => run.id}
        />
      </div>
    </div>
  ),
  "data-table-states": () => (
    <div className="flex flex-col gap-8">
      <DataTable
        label="Runs loading"
        columns={RUN_COLUMNS}
        rows={[]}
        rowKey={(run) => run.id}
        loading
        loadingRows={3}
      />
      <DataTable
        label="No runs"
        columns={RUN_COLUMNS}
        rows={[]}
        rowKey={(run) => run.id}
        empty={
          <EmptyState
            title="No runs in these dates"
            description="Widen the dates or clear the station filter."
          />
        }
      />
    </div>
  ),
  "stat-card": () => (
    <div className="grid max-w-3xl grid-cols-2 gap-3 medium:grid-cols-4">
      <StatCard label="Runs" value="9" hint="Dec 3 – Dec 10" />
      <StatCard label="Tokens" value={formatTokens(1_361_400)} hint="in and out" />
      <StatCard
        label="Cost"
        value={formatCost(11_440_100)}
        delta={{ label: "+12%", tone: "negative" }}
      />
      <StatCard label="Waited for you" value={formatDuration(744)} hint="median" />
    </div>
  ),
  "key-value": () => (
    <div className="flex max-w-2xl flex-col gap-8">
      <KeyValue
        items={[
          { label: "Provider", value: "claude-code" },
          { label: "Runtime", value: "Host" },
          {
            label: "Autonomy",
            hint: "How far it goes without asking",
            value: "Default",
          },
          {
            label: "Verbosity",
            hint: "How much it writes in its comments",
            value: "Low",
          },
          { label: "Branch", value: <span className="font-mono text-label">fogon/FOGO-2</span> },
        ]}
      />
      <KeyValue
        layout="grid"
        items={[
          { label: "Status", value: <StatusBadge status="cooking" size="sm" /> },
          { label: "Station", value: stationName("developer") },
          { label: "Fired", value: <Timestamp at={minutesAgo(40)} now={NOW} timeZone={ZONE} /> },
          { label: "Cost", value: formatCost(1_355_100) },
        ]}
      />
    </div>
  ),
  "code-snippet": () => (
    <div className="flex max-w-sm flex-col gap-3">
      <CodeSnippet code="gh auth login" />
      <CodeSnippet code="fogond" copyLabel="Copy the command" />
      <CodeSnippet code="fogon init --project fogon.dev --template brigade --runtime host" />
    </div>
  ),
  timeline: () => (
    <Timeline
      className="max-w-lg"
      timeZone={ZONE}
      items={[
        {
          id: "1",
          at: minutesAgo(42),
          icon: <MessageSquare size={14} strokeWidth={1.75} />,
          actor: stationName("chief-of-staff"),
          text: "handed FOGO-2 to the Developer",
        },
        {
          id: "2",
          at: minutesAgo(38),
          icon: <GitBranch size={14} strokeWidth={1.75} />,
          actor: stationName("developer"),
          text: "Created the branch",
          object: "fogon/FOGO-2",
        },
        {
          id: "3",
          at: minutesAgo(31),
          icon: <FilePen size={14} strokeWidth={1.75} />,
          actor: stationName("developer"),
          text: "Edited",
          object: "apps/site/src/components/landing/pricing/Hero.astro",
          objectKind: "path",
        },
        {
          id: "4",
          at: minutesAgo(29),
          icon: <Terminal size={14} strokeWidth={1.75} />,
          actor: stationName("developer"),
          text: "Ran",
          object: "pnpm --filter site test",
        },
      ]}
    />
  ),
  sheet: ({ alone }) => (
    <Sheet
      defaultOpen={alone}
      trigger={
        <SheetTrigger asChild>
          <Button>Open FOGO-2</Button>
        </SheetTrigger>
      }
      title={<IssueLink issueKey="FOGO-2" title="Landing page hero and pricing copy" />}
      description="On the burner of the Developer"
      actions={<Button size="sm">Open the pass</Button>}
    >
      <div className="flex flex-col gap-6">
        <KeyValue
          items={[
            {
              label: "Status",
              value: <StatusBadge status="cooking" size="sm" label="In development" />,
            },
            { label: "Station", value: stationName("developer") },
            { label: "Fired", value: <Timestamp at={minutesAgo(40)} now={NOW} timeZone={ZONE} /> },
          ]}
        />
        <DataTable
          label="Runs of FOGO-2"
          columns={RUN_COLUMNS.filter((column) => column.key !== "issue")}
          rows={RUNS.slice(0, 3)}
          rowKey={(run) => run.id}
        />
      </div>
    </Sheet>
  ),
  disclosure: () => (
    <div className="flex max-w-md flex-col gap-4">
      <Disclosure title="Advanced" description="Personality knobs">
        <KeyValue items={[{ label: "Autonomy", value: "Default" }]} />
      </Disclosure>
      <Disclosure title="Advanced, open" defaultOpen>
        <KeyValue
          items={[
            { label: "Autonomy", value: "Default", hint: "How far it goes without asking" },
            { label: "Verbosity", value: "Low" },
          ]}
        />
      </Disclosure>
    </div>
  ),
  menu: ({ alone }) => (
    <div className="flex h-56 items-start gap-6">
      <Menu
        label="More actions for FOGO-2"
        defaultOpen={alone}
        align="start"
        items={[
          {
            label: "Copy the key",
            icon: <Copy size={16} strokeWidth={1.75} />,
            shortcut: ["⌘", "C"],
            onSelect: () => {},
          },
          { label: "Ask in the chat", icon: <MessageSquare size={16} strokeWidth={1.75} /> },
          { type: "separator" },
          { label: "Archive", icon: <Archive size={16} strokeWidth={1.75} />, disabled: true },
        ]}
      />
      <Menu label="More" size="xs" items={[{ label: "Remove project" }]} />
    </div>
  ),
  labels: () => (
    <dl className="grid max-w-md grid-cols-[10rem_1fr] gap-x-4 gap-y-2">
      <Pair raw="in_dev" shown={issueStatusLabel("in_dev")} />
      <Pair raw="ready_for_human" shown={issueStatusLabel("ready_for_human")} />
      <Pair raw="chief-of-staff" shown={stationName("chief-of-staff")} />
      <Pair raw="unmapped" shown={stationName("unmapped")} />
      <Pair raw="1355100 (micros)" shown={formatCost(1_355_100)} />
      <Pair raw="744 (seconds)" shown={formatDuration(744)} />
      <Pair raw="99400 (tokens)" shown={formatTokens(99_400)} />
      <Pair raw="ci: pending" shown={<StatusBadge size="sm" {...ciLabel("pending")} />} />
      <Pair
        raw="review: changes_requested"
        shown={<StatusBadge size="sm" {...(reviewLabel("changes_requested") ?? ciLabel("none"))} />}
      />
      <Pair
        raw="pr: merged"
        shown={<StatusBadge size="sm" {...(prStateLabel("merged") ?? ciLabel("none"))} />}
      />
      <Pair raw="verdict: fail" shown={<StatusBadge size="sm" {...verdictLabel("fail")} />} />
      <Pair
        raw="check: failing"
        shown={<StatusBadge size="sm" {...checkStateLabel("failing")} />}
      />
      <Pair
        raw="criterion: not_run"
        shown={<StatusBadge size="sm" {...criterionLabel("not_run")} />}
      />
      <Pair
        raw="mergeability: conflict"
        shown={<StatusBadge size="sm" {...mergeabilityLabel("conflict")} />}
      />
      <Pair
        raw="merge: already_merged"
        shown={<StatusBadge size="sm" {...mergeLabel("already_merged")} />}
      />
      <Pair raw="command_not_allowed" shown={refusalReasonLabel("command_not_allowed")} />
      <Pair raw="missing_file" shown={problemKindLabel("missing_file")} />
      <Pair raw="billing: api" shown={billingLabel("api")} />
      <Pair raw="null (a cell)" shown={<CellValue value={null} />} />
      <Pair raw="pullRequests(1)" shown={pullRequests(1)} />
      <Pair raw="pullRequests(2)" shown={pullRequests(2)} />
      <Pair
        raw="safeHttpsUrl(https://…)"
        shown={safeHttpsUrl("https://github.com/fogondev/fogon/pull/12")?.host ?? MISSING_URL}
      />
      <Pair
        raw="safeHttpsUrl(http://…)"
        shown={safeHttpsUrl("http://example.com")?.host ?? MISSING_URL}
      />
      <Pair raw="githubProblem(gh_missing)" shown={githubProblem("gh_missing")?.title} />
      <Pair
        raw="githubProblem(null)"
        shown={githubProblem(null) === null ? "GitHub is fine" : ""}
      />
    </dl>
  ),
};
