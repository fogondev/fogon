import { buildPath, type components, isIssueKey, isName, keys } from "@fogon/fogond-client";
import {
  BurnerCard,
  Button,
  Card,
  EmptyState,
  formatDuration,
  IssueLink,
  OrderUp,
  Page,
  PageHeader,
  PassLamp,
  Rail,
  RailTicket,
  Section,
  SegmentedControl,
  Select,
  Skeleton,
  StatusPill,
  stationCharacterState,
  stationName,
  stationStateLabel,
  stationStatus,
  Timestamp,
  useArrivals,
} from "@fogon/ui";
import { STATUSES } from "@fogon/ui-tokens/status";
import { useQuery } from "@tanstack/react-query";
import { type ReactNode, useEffect, useRef } from "react";
import { Link, useSearchParams } from "react-router";
import { useConnectionState, useFogond, useKitchenClosed } from "../../app/connection.tsx";
import { FogondErrorNotice, type FogondErrorWords } from "../../app/errors.tsx";
import { useKitchenState } from "../../app/KitchenEmber.tsx";
import { useNarrowWindow } from "../../app/sidebar-layout.ts";
import { IssueDetail, type IssuePlace } from "./IssueDetail.tsx";
import { kitchenPill, useWindowAtMost } from "./kitchen-pill.ts";

type ServiceBoard = components["schemas"]["Service"];
type IssueRef = components["schemas"]["IssueRef"];
type Burner = ServiceBoard["burners"][number];
type Kitchen = components["schemas"]["Kitchen"];

/** The project filter's value for "every project": never a project name (names start with a letter). */
const ALL = "*";
/** Up to this many projects the filter is a segmented control (with "All projects"); past it, a select. */
const SEGMENTED_MAX = 3;

/** What the service board says when its read fails (`app/errors.tsx` has the shared words). */
const SERVICE_ERRORS: FogondErrorWords = {
  what: "The service board",
  setup: "The service board fills in",
  codes: {
    not_allowed: {
      title: "The service board is not available",
      body: "This connection is not allowed to read the board.",
    },
  },
};

/** A moment `seconds` before the board was collected: what the daemon's ages count from. */
function secondsBefore(base: number, seconds: number | null): number | null {
  return seconds === null ? null : base - seconds * 1000;
}

/** A repository as a person says it: `fogondev/fogon` for `https://github.com/fogondev/fogon.git`. */
export function repoName(repo: string): string {
  try {
    const path = new URL(repo).pathname.replace(/^\/+/, "").replace(/\.git$/, "");
    return path === "" ? repo : path;
  } catch {
    return repo;
  }
}

/** Where the selected issue stands on the board (rail, burner, pass), from the board itself; null elsewhere. */
function placeOf(
  data: ServiceBoard | undefined,
  key: string | null,
  base: number,
): IssuePlace | null {
  if (data === undefined || key === null) {
    return null;
  }
  const burner = data.burners.find((b) => b.issue?.key === key);
  if (burner !== undefined) {
    return {
      kind: "burner",
      agent: burner.agent,
      role: burner.role,
      state: burner.state,
      since: secondsBefore(base, burner.on_burner_seconds),
    };
  }
  const order = data.pass.find((i) => i.key === key);
  if (order !== undefined) {
    return { kind: "pass", prCount: order.pr_count, waitingSeconds: order.waiting_seconds };
  }
  const ticket = data.rail.find((i) => i.key === key);
  if (ticket !== undefined) {
    return {
      kind: "rail",
      firedAt: ticket.fired_at,
      repo: ticket.repo === null ? null : repoName(ticket.repo),
    };
  }
  return null;
}

/** "2 PRs ready to taste", or "Ready to taste" when no pull request is linked. */
function readyToTaste(prs: number): string {
  if (prs === 0) {
    return "Ready to taste";
  }
  return `${prs === 1 ? "1 PR" : `${prs} PRs`} ready to taste`;
}

/** Today's figures as the reference's "Today's service": a word, what it counts, the number. */
function TodayRow({ label, hint, value }: { label: string; hint: string; value: ReactNode }) {
  return (
    <div className="flex items-baseline justify-between gap-3">
      <dt className="min-w-0 text-body text-ink-muted">
        {label} <span className="text-label text-ink-faint">{hint}</span>
      </dt>
      <dd className="font-mono text-body font-semibold text-ink-foreground tabular-nums">
        {value}
      </dd>
    </div>
  );
}

/** The project filter: a segmented control for a few projects, a select for many. */
function ProjectFilter({
  projects,
  value,
  onChange,
}: {
  projects: readonly string[];
  value: string | null;
  onChange: (project: string | null) => void;
}) {
  const pick = (next: string) => onChange(next === ALL ? null : next);
  const options = [
    { value: ALL, label: "All projects" },
    ...projects.map((name) => ({ value: name, label: name })),
  ];
  if (projects.length <= SEGMENTED_MAX) {
    return (
      <SegmentedControl
        label="Project"
        size="sm"
        value={value ?? ALL}
        onValueChange={pick}
        options={options}
      />
    );
  }
  return (
    <Select
      label="Project"
      size="sm"
      value={value ?? ALL}
      onValueChange={pick}
      options={options}
      className="w-48"
    />
  );
}

/**
 * The service board (spec A9), as Andrew's KitchenV2: the rail of paper tickets waiting to be fired, the burners
 * with each station on its stove, and the pass under the lamps beside them with today's numbers; one issue's detail
 * opens beside the board.
 */
export function Service() {
  const client = useFogond();
  const connection = useConnectionState();
  const ready = connection.kind === "connected" && !connection.setupMode;
  const closed = useKitchenClosed();
  const narrow = useNarrowWindow();
  // Below the ultrawide the detail takes the aside's place: the board keeps its room.
  const belowUltra = useWindowAtMost(1600);
  const [params, setParams] = useSearchParams();
  const projectParam = params.get("project");
  const project = projectParam !== null && isName(projectParam) ? projectParam : null;
  const issueParam = params.get("issue");
  const selected = issueParam !== null && isIssueKey(issueParam) ? issueParam : null;

  const board = useQuery({
    queryKey: keys.service(project),
    queryFn: () =>
      client.get<ServiceBoard>(buildPath(["service"], project === null ? {} : { project })),
    enabled: ready,
  });
  const kitchen = useQuery({
    queryKey: keys.kitchen(),
    queryFn: () => client.get<Kitchen>(buildPath(["kitchen"])),
    enabled: ready,
  });
  const kitchenState = useKitchenState();

  const setParam = (name: string, value: string | null) =>
    setParams(
      (old) => {
        const next = new URLSearchParams(old);
        if (value === null) {
          next.delete(name);
        } else {
          next.set(name, value);
        }
        return next;
      },
      { replace: true },
    );

  // The ticket an issue was opened from (`<section>:<key>`), so closing its detail gives it the focus back.
  const source = useRef<string | null>(null);
  const refocus = useRef<string | null>(null);
  const select = (from: string, key: string) => {
    source.current = `${from}:${key}`;
    setParam("issue", key);
  };
  const close = () => {
    // Opened from the URL, the detail has no ticket of its own: the first one of the issue takes the focus.
    refocus.current = source.current?.endsWith(`:${selected}`) ? source.current : `any:${selected}`;
    setParam("issue", null);
  };
  useEffect(() => {
    if (selected !== null || refocus.current === null) {
      return;
    }
    const target = refocus.current;
    refocus.current = null;
    const key = target.slice(target.indexOf(":") + 1);
    // Keys and section names are plain (`FOGO-12`, `rail`): they need no escaping in a selector.
    const row =
      document.querySelector(`[data-issue-row="${target}"]`) ??
      document.querySelector(`[data-issue-row$=":${key}"]`);
    row?.closest<HTMLElement>("button")?.focus();
  }, [selected]);

  const data = board.data;
  const collectedAt = Date.parse(data?.collected_at ?? "");
  const base = Number.isNaN(collectedAt) ? Date.now() : collectedAt;

  const rail = [...(data?.rail ?? [])].sort((a, b) => {
    const x = a.fired_at === null ? Number.POSITIVE_INFINITY : Date.parse(a.fired_at);
    const y = b.fired_at === null ? Number.POSITIVE_INFINITY : Date.parse(b.fired_at);
    return x === y ? a.key.localeCompare(b.key) : x - y;
  });
  // What needs the human first, idle stations last; the daemon's order otherwise.
  const rank = (burner: Burner) => STATUSES[stationStatus(burner.state)].rank;
  const burners = [...(data?.burners ?? [])].sort((a, b) => rank(a) - rank(b));
  const fired = useArrivals(data === undefined ? undefined : rail.map((issue) => issue.key));
  const upNow = useArrivals(data?.pass.map((issue) => issue.key));
  // A ticket a station just took (a burner with an issue it did not have when the board first showed): it lands.
  const landed = useArrivals(
    data?.burners.flatMap((b) => (b.issue === null ? [] : [`${b.agent}:${b.issue.key}`])),
  );

  const known: IssueRef | null =
    selected === null || data === undefined
      ? null
      : (data.rail.find((i) => i.key === selected) ??
        data.pass.find((i) => i.key === selected) ??
        data.burners.find((b) => b.issue?.key === selected)?.issue ??
        null);
  const place = placeOf(data, selected, base);

  const projects = (kitchen.data?.projects ?? []).map((p) => p.name);
  const pill = kitchenPill(kitchenState.data, closed === null);

  const header = (
    <PageHeader
      title="Service"
      status={pill === null ? undefined : <StatusPill status={pill.status}>{pill.text}</StatusPill>}
      actions={
        <>
          {projects.length === 0 ? null : (
            <ProjectFilter
              projects={projects}
              value={project}
              onChange={(next) => setParam("project", next)}
            />
          )}
          {/* The head chef takes the orders: the project's chat (every project's home without a filter). */}
          <Button asChild variant="secondary" size="lg">
            <Link to={project === null ? "/chat" : `/chat/${encodeURIComponent(project)}`}>
              Talk to the Chief of Staff
            </Link>
          </Button>
        </>
      }
    />
  );

  if (board.isError) {
    return (
      <Page header={header}>
        <FogondErrorNotice
          error={board.error}
          onRetry={() => void board.refetch()}
          words={SERVICE_ERRORS}
        />
      </Page>
    );
  }

  const loading = data === undefined;
  const atPass = data?.pass ?? [];

  const railSection = (
    <Section
      title="The rail"
      count={data?.rail.length}
      description="Waiting for a burner. The Chief of Staff fires them oldest first."
    >
      {loading ? (
        <div aria-busy="true" className="flex gap-3 overflow-hidden px-2 pt-4">
          <span className="sr-only">Loading the rail</span>
          {[0, 1, 2].map((n) => (
            <Skeleton key={n} className="h-32 w-50 shrink-0 rounded-paper" />
          ))}
        </div>
      ) : rail.length === 0 ? (
        <Card variant="panel">
          <EmptyState
            title="Nothing is waiting in the rail"
            description="Todo issues show up here, oldest first."
          />
        </Card>
      ) : (
        <Rail label="The rail">
          {rail.map((issue, index) => (
            <RailTicket
              key={issue.key}
              index={index}
              issueKey={issue.key}
              title={issue.title ?? "Untitled issue"}
              meta={
                issue.fired_at === null ? undefined : (
                  <span>
                    fired <Timestamp at={issue.fired_at} />
                  </span>
                )
              }
              footer={`for ${issue.repo === null ? issue.project : repoName(issue.repo)}`}
              arriving={fired.has(issue.key)}
              selected={issue.key === selected}
              onSelect={() => select("rail", issue.key)}
              // Gives the focus back to this ticket when the issue's detail closes.
              data-issue-row={`rail:${issue.key}`}
            />
          ))}
        </Rail>
      )}
    </Section>
  );

  const burnerSection = (
    <Section title="Burners" count={data?.burners.length}>
      {loading ? (
        <div
          aria-busy="true"
          className="grid grid-cols-[repeat(auto-fill,minmax(184px,1fr))] gap-3"
        >
          <span className="sr-only">Loading the burners</span>
          {[0, 1, 2, 3].map((n) => (
            <Skeleton key={n} className="h-68 rounded-panel" />
          ))}
        </div>
      ) : burners.length === 0 ? (
        <Card variant="panel">
          <EmptyState
            title="No stations yet"
            description="The brigade shows up here once the kitchen is set up."
          />
        </Card>
      ) : (
        <ul
          aria-label="Burners"
          // As many columns as fit, and the row filled: on an ultrawide four stations take the whole board, their
          // stoves and characters growing with their cards. A burner never grows past 480 px, so a brigade of one
          // or two is not stretched into banners.
          className="grid grid-cols-[repeat(auto-fit,minmax(min(100%,184px),1fr))] gap-3"
          style={{
            maxWidth: `calc(${burners.length} * 30rem + ${burners.length - 1} * 0.75rem)`,
          }}
        >
          {burners.map((burner) => {
            const on = burner.issue;
            const since = secondsBefore(base, burner.on_burner_seconds);
            return (
              <BurnerCard
                key={burner.agent}
                station={burner.role}
                agent={burner.agent}
                name={stationName(burner.agent)}
                state={stationCharacterState(burner.state)}
                status={stationStatus(burner.state)}
                statusLabel={stationStateLabel(burner.state)}
                highlightKey={burner.state}
                landing={
                  on !== null && landed.has(`${burner.agent}:${on.key}`) ? on.key : undefined
                }
                issue={
                  on === null ? (
                    "Nothing on the burner"
                  ) : (
                    <IssueLink issueKey={on.key} title={on.title ?? "Untitled issue"} wrap />
                  )
                }
                time={
                  since === null ? undefined : (
                    <>
                      lit <Timestamp at={since} />
                    </>
                  )
                }
                {...(on === null
                  ? {}
                  : {
                      onSelect: () => select("burners", on.key),
                      selected: on.key === selected,
                      buttonProps: { "data-issue-row": `burners:${on.key}` },
                    })}
              />
            );
          })}
        </ul>
      )}
    </Section>
  );

  // The pass under the lamps: the lamp is on while something waits; the oldest order is the one primary.
  const aside = (
    <>
      {/* The lamp hangs from the aside's ceiling: up through its 24 px padding. */}
      <PassLamp lit={atPass.length > 0} className="-mt-6" />
      <Section title="The pass" count={data?.pass.length} className="-mt-4">
        {loading ? (
          <div aria-busy="true">
            <span className="sr-only">Loading the pass</span>
            <Skeleton className="h-44 rounded-panel" />
          </div>
        ) : atPass.length === 0 ? (
          <Card variant="panel">
            <EmptyState
              title="Nothing is waiting at the pass"
              description="Issues ready for you show up here."
            />
          </Card>
        ) : (
          <ul aria-label="The pass" className="flex flex-col gap-3">
            {atPass.map((issue, index) => {
              return (
                <li key={issue.key}>
                  <OrderUp
                    title="Order up!"
                    ringing={index === 0}
                    lit={index === 0}
                    arriving={upNow.has(issue.key)}
                    issue={
                      <IssueLink
                        issueKey={issue.key}
                        title={issue.title ?? "Untitled issue"}
                        wrap
                      />
                    }
                    onSelect={() => select("pass", issue.key)}
                    selected={issue.key === selected}
                    buttonProps={{ "data-issue-row": `pass:${issue.key}` }}
                    action={
                      <Button
                        asChild
                        variant={index === 0 ? "primary" : "secondary"}
                        size="lg"
                        className="w-full"
                      >
                        <Link
                          to={`/pass/${issue.key}`}
                          aria-label={`Taste ${issue.key} at the pass`}
                        >
                          Taste it
                        </Link>
                      </Button>
                    }
                  >
                    {readyToTaste(issue.pr_count)}
                    {issue.waiting_seconds === null
                      ? null
                      : ` · waiting ${formatDuration(issue.waiting_seconds, { coarse: true })}`}
                  </OrderUp>
                </li>
              );
            })}
          </ul>
        )}
      </Section>
      <Section title="Today">
        <Card variant="panel">
          {loading ? (
            <div aria-busy="true" className="flex flex-col gap-3">
              <span className="sr-only">Loading today's numbers</span>
              <Skeleton className="h-5" />
              <Skeleton className="h-5" />
              <Skeleton className="h-5" />
            </div>
          ) : (
            // A labeled group of figures, not a form: a fieldset would bring its border and padding.
            // biome-ignore lint/a11y/useSemanticElements: the definition list is the group.
            // biome-ignore lint/a11y/noInteractiveElementToNoninteractiveRole: a dl is not interactive.
            <dl role="group" aria-label="Today" className="flex flex-col gap-2.5">
              <TodayRow label="Served" hint="done today" value={data.today.served} />
              <TodayRow label="Sent back" hint="by a gate today" value={data.today.sent_back} />
              <TodayRow label="Burned" hint="blocked now" value={data.today.burned} />
            </dl>
          )}
        </Card>
      </Section>
    </>
  );

  const detail =
    selected === null ? null : (
      <IssueDetail
        issueKey={selected}
        issue={known}
        place={place}
        presentation={narrow ? "sheet" : "panel"}
        onClose={close}
      />
    );
  // Beside the detail panel on a window under the ultrawide, the pass steps aside for it.
  const showAside = detail === null || narrow || !belowUltra;

  return (
    <div className="flex h-full min-h-0">
      <Page
        header={header}
        // Below 1100 px the pass comes first: the view's one primary ("Taste it") is not a long scroll away.
        {...(showAside
          ? { aside, asideLabel: "The pass under the lamps", asideBelow: "before" as const }
          : {})}
      >
        {railSection}
        {burnerSection}
      </Page>
      {detail}
    </div>
  );
}
