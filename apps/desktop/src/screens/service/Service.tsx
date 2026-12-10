import { Ember, stationEmberState } from "@fogon/brand";
import {
  buildPath,
  type components,
  FogondError,
  isIssueKey,
  isName,
  keys,
} from "@fogon/fogond-client";
import {
  Button,
  Card,
  EmptyState,
  IssueLink,
  List,
  ListRow,
  ListSkeleton,
  Notice,
  Page,
  PageHeader,
  Section,
  SegmentedControl,
  Select,
  Skeleton,
  StatCard,
  StatusBadge,
  stationName,
  stationStateLabel,
  stationStatus,
  Timestamp,
} from "@fogon/ui";
import { STATUSES } from "@fogon/ui-tokens/status";
import { useQuery } from "@tanstack/react-query";
import { type ReactNode, useEffect, useRef } from "react";
import { Link, useSearchParams } from "react-router";
import { useConnectionState, useFogond } from "../../app/connection.tsx";
import { useNarrowWindow } from "../../app/sidebar-layout.ts";
import { IssueDetail } from "./IssueDetail.tsx";

type ServiceBoard = components["schemas"]["Service"];
type IssueRef = components["schemas"]["IssueRef"];
type Burner = ServiceBoard["burners"][number];
type Kitchen = components["schemas"]["Kitchen"];

/** The project filter's value for "every project": never a project name (names start with a letter). */
const ALL = "*";
/** Up to this many projects the filter is a segmented control (with "All projects"); past it, a select. */
const SEGMENTED_MAX = 3;

function codeOf(error: unknown): string {
  return error instanceof FogondError ? error.code : "unknown";
}

function ErrorNotice({ error, onRetry }: { error: unknown; onRetry: () => void }) {
  const retry = (
    <Button size="sm" onClick={onRetry}>
      Try again
    </Button>
  );
  switch (codeOf(error)) {
    case "setup_required":
      return (
        <Notice
          title="Fogón is not set up yet"
          action={
            <Button asChild size="sm">
              <Link to="/welcome">Go to setup</Link>
            </Button>
          }
        >
          The service board fills in once the kitchen is set up.
        </Notice>
      );
    case "not_allowed":
      return (
        <Notice title="The service board is not available">
          This connection is not allowed to read the board.
        </Notice>
      );
    case "orchestrator_unavailable":
      return (
        <Notice title="Multica did not answer" action={retry}>
          Fogón could not reach Multica. Nothing was lost; try again in a moment.
        </Notice>
      );
    default:
      return (
        <Notice title="The service board failed" action={retry}>
          Something went wrong talking to the daemon ({codeOf(error)}).
        </Notice>
      );
  }
}

/** An issue as a row's title: key and title on one line. */
function IssueTitle({ issue }: { issue: IssueRef }) {
  return <IssueLink issueKey={issue.key} title={issue.title ?? "Untitled issue"} />;
}

/** A moment `seconds` before the board was collected: what the daemon's ages count from. */
function secondsBefore(base: number, seconds: number | null): number | null {
  return seconds === null ? null : base - seconds * 1000;
}

/** A section's list inside one flat surface: rows, never a stack of cards. */
function Surface({ children }: { children: ReactNode }) {
  return (
    <Card padding="none" className="p-1">
      {children}
    </Card>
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

/** The service board (spec A9): the burners, the pass, the rail and today's counts, with one issue's detail. */
export function Service() {
  const client = useFogond();
  const connection = useConnectionState();
  const ready = connection.kind === "connected" && !connection.setupMode;
  const narrow = useNarrowWindow();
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

  // The row an issue was opened from (`<section>:<key>`), so closing its detail gives that row the focus back.
  const source = useRef<string | null>(null);
  const refocus = useRef<string | null>(null);
  const select = (from: string, key: string) => {
    source.current = `${from}:${key}`;
    setParam("issue", key);
  };
  const close = () => {
    // Opened from the URL, the detail has no row of its own: the first row of the issue takes the focus.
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

  const known: IssueRef | null =
    selected === null || data === undefined
      ? null
      : (data.rail.find((i) => i.key === selected) ??
        data.pass.find((i) => i.key === selected) ??
        data.burners.find((b) => b.issue?.key === selected)?.issue ??
        null);
  const handler =
    selected === null
      ? null
      : (data?.burners.find((b) => b.issue?.key === selected)?.agent ?? null);

  const projects = (kitchen.data?.projects ?? []).map((p) => p.name);

  const header = (
    <PageHeader
      title="Service"
      actions={
        projects.length === 0 ? undefined : (
          <ProjectFilter
            projects={projects}
            value={project}
            onChange={(next) => setParam("project", next)}
          />
        )
      }
    />
  );

  let content: ReactNode;
  if (board.isError) {
    content = <ErrorNotice error={board.error} onRetry={() => void board.refetch()} />;
  } else {
    const loading = data === undefined;
    // One grid of three columns for the figures and the board, so every edge lines up: the burners take two
    // columns and the pass and the rail the third once the board has 56rem (whatever the window and the detail
    // panel leave); under that, the board is one column, burners first.
    content = (
      <div className="@container">
        <div className="grid gap-x-4 gap-y-8 @min-[56rem]:grid-cols-3">
          {/* Today's three figures as a labeled group once they are in (a fieldset would break the grid). */}
          <div
            {...(loading ? { "aria-busy": true } : { role: "group", "aria-label": "Today" })}
            className="col-span-full grid grid-cols-3 gap-4"
          >
            <StatCard
              label="Served"
              value={loading ? <Skeleton className="my-1 h-5 w-8" /> : data.today.served}
              hint="Done today"
            />
            <StatCard
              label="Sent back"
              value={loading ? <Skeleton className="my-1 h-5 w-8" /> : data.today.sent_back}
              hint="By a gate today"
            />
            <StatCard
              label="Burned"
              value={loading ? <Skeleton className="my-1 h-5 w-8" /> : data.today.burned}
              hint="Blocked now"
            />
          </div>
          <Section title="Burners" count={data?.burners.length} className="@min-[56rem]:col-span-2">
            <Surface>
              {loading ? (
                <ListSkeleton label="Loading the burners" rows={3} twoLine leading />
              ) : burners.length === 0 ? (
                <EmptyState
                  title="No stations yet"
                  description="The brigade shows up here once the kitchen is set up."
                />
              ) : (
                <List label="Burners">
                  {burners.map((burner) => {
                    const on = burner.issue;
                    const since = secondsBefore(base, burner.on_burner_seconds);
                    return (
                      <ListRow
                        key={burner.agent}
                        leading={
                          <Ember
                            state={stationEmberState(burner.state)}
                            station={burner.role}
                            size={28}
                            label={`${stationName(burner.agent)}: ${stationStateLabel(burner.state)}`}
                          />
                        }
                        title={
                          <span className="flex min-w-0 items-baseline gap-2">
                            <span className="truncate">{stationName(burner.agent)}</span>
                            {since === null ? null : (
                              <Timestamp at={since} className="text-label text-ink-faint" />
                            )}
                          </span>
                        }
                        description={
                          on === null ? "Nothing on the burner" : <IssueTitle issue={on} />
                        }
                        trailing={
                          <StatusBadge
                            status={stationStatus(burner.state)}
                            label={stationStateLabel(burner.state)}
                            size="sm"
                          />
                        }
                        {...(on === null
                          ? {}
                          : {
                              onSelect: () => select("burners", on.key),
                              selected: on.key === selected,
                              // Gives the focus back to this row when the issue's detail closes.
                              "data-issue-row": `burners:${on.key}`,
                            })}
                      />
                    );
                  })}
                </List>
              )}
            </Surface>
          </Section>
          <div className="flex min-w-0 flex-col gap-8">
            <Section title="The pass" count={data?.pass.length}>
              <Surface>
                {loading ? (
                  <ListSkeleton label="Loading the pass" rows={2} />
                ) : data.pass.length === 0 ? (
                  <EmptyState
                    title="Nothing is waiting at the pass"
                    description="Issues ready for you show up here."
                  />
                ) : (
                  <List label="The pass">
                    {data.pass.map((issue) => {
                      const since = secondsBefore(base, issue.waiting_seconds);
                      return (
                        <ListRow
                          key={issue.key}
                          title={<IssueTitle issue={issue} />}
                          data-issue-row={`pass:${issue.key}`}
                          trailing={
                            <>
                              {issue.pr_count > 0 && (
                                <span>
                                  {issue.pr_count === 1 ? "1 PR" : `${issue.pr_count} PRs`}
                                </span>
                              )}
                              {since === null ? null : <Timestamp at={since} />}
                            </>
                          }
                          actions={
                            <Button asChild size="xs" variant="ghost">
                              <Link
                                to={`/pass/${issue.key}`}
                                aria-label={`Open the pass of ${issue.key}`}
                              >
                                Open the pass
                              </Link>
                            </Button>
                          }
                          onSelect={() => select("pass", issue.key)}
                          selected={issue.key === selected}
                        />
                      );
                    })}
                  </List>
                )}
              </Surface>
            </Section>
            <Section title="The rail" count={data?.rail.length}>
              <Surface>
                {loading ? (
                  <ListSkeleton label="Loading the rail" rows={3} />
                ) : rail.length === 0 ? (
                  <EmptyState
                    title="Nothing is waiting in the rail"
                    description="Todo issues show up here, oldest first."
                  />
                ) : (
                  <List label="The rail">
                    {rail.map((issue) => (
                      <ListRow
                        key={issue.key}
                        title={<IssueTitle issue={issue} />}
                        data-issue-row={`rail:${issue.key}`}
                        trailing={
                          issue.fired_at === null ? undefined : <Timestamp at={issue.fired_at} />
                        }
                        onSelect={() => select("rail", issue.key)}
                        selected={issue.key === selected}
                      />
                    ))}
                  </List>
                )}
              </Surface>
            </Section>
          </div>
        </div>
      </div>
    );
  }

  const detail =
    selected === null ? null : (
      <IssueDetail
        issueKey={selected}
        issue={known}
        handler={handler}
        presentation={narrow ? "sheet" : "panel"}
        onClose={close}
      />
    );

  return (
    <div className="flex h-full min-h-0">
      <Page header={header}>{content}</Page>
      {detail}
    </div>
  );
}
