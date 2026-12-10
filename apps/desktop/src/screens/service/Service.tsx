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
  Chip,
  type ChipTone,
  EmptyState,
  Notice,
  PageTitle,
  SectionHeading,
  Skeleton,
} from "@fogon/ui";
import { useQuery } from "@tanstack/react-query";
import { Link, useSearchParams } from "react-router";
import { useConnectionState, useFogond } from "../../app/connection.tsx";
import { formatAge, formatSeconds } from "./format.ts";
import { IssueDetail } from "./IssueDetail.tsx";

type ServiceBoard = components["schemas"]["Service"];
type IssueRef = components["schemas"]["IssueRef"];
type Kitchen = components["schemas"]["Kitchen"];
type StationState = components["schemas"]["StationState"];

const STATE_LABEL: Record<StationState, string> = {
  cooking: "Cooking",
  listening: "Listening",
  waiting_on_you: "Waiting on you",
  handed_off: "Handed off",
  idle: "Idle",
};

const STATE_TONE: Record<StationState, ChipTone> = {
  cooking: "running",
  listening: "neutral",
  waiting_on_you: "warning",
  handed_off: "neutral",
  idle: "neutral",
};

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
            <Link to="/welcome" className="text-status-running underline">
              Go to setup
            </Link>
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

/** A button that selects an issue (untrusted text goes through React as text, never as markup). */
function IssueButton({
  issue,
  selected,
  onSelect,
  children,
}: {
  issue: IssueRef;
  selected: boolean;
  onSelect: (key: string) => void;
  children?: React.ReactNode;
}) {
  return (
    <button
      type="button"
      aria-pressed={selected}
      onClick={() => onSelect(issue.key)}
      className="flex min-w-0 flex-1 items-center gap-2 text-left"
    >
      <span className="font-mono text-label">{issue.key}</span>
      <span className="min-w-0 truncate text-body-sm">{issue.title ?? "Untitled issue"}</span>
      {children}
    </button>
  );
}

/** The service board (spec A9): the rail, one burner per station, the pass and today's counts. */
export function Service() {
  const client = useFogond();
  const connection = useConnectionState();
  const ready = connection.kind === "connected" && !connection.setupMode;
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
  const select = (key: string) => setParam("issue", key);

  const data = board.data;
  const now = Date.now();
  const railSorted = [...(data?.rail ?? [])].sort((a, b) => {
    const x = a.fired_at === null ? Number.POSITIVE_INFINITY : Date.parse(a.fired_at);
    const y = b.fired_at === null ? Number.POSITIVE_INFINITY : Date.parse(b.fired_at);
    return x === y ? a.key.localeCompare(b.key) : x - y;
  });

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

  const projects = kitchen.data?.projects ?? [];

  let board_: React.ReactNode;
  if (board.isError) {
    board_ = <ErrorNotice error={board.error} onRetry={() => void board.refetch()} />;
  } else if (data === undefined) {
    board_ = (
      <div className="flex flex-col gap-3" aria-busy>
        <Skeleton className="h-16" />
        <Skeleton className="h-24" />
      </div>
    );
  } else {
    board_ = (
      <div className="grid gap-4 lg:grid-cols-2">
        <div className="flex flex-col gap-4">
          <section aria-labelledby="rail-title" className="flex flex-col gap-2">
            <SectionHeading id="rail-title">The rail</SectionHeading>
            {railSorted.length === 0 ? (
              <EmptyState
                title="Nothing is waiting in the rail"
                description="Todo issues show up here, oldest first."
              />
            ) : (
              <ol aria-label="The rail" className="flex flex-col gap-2">
                {railSorted.map((issue) => (
                  <li key={issue.key}>
                    <Card className="flex items-center gap-2 p-3">
                      <IssueButton
                        issue={issue}
                        selected={issue.key === selected}
                        onSelect={select}
                      >
                        <span className="ml-auto text-label text-ink-muted">
                          {formatAge(issue.fired_at, now)}
                        </span>
                      </IssueButton>
                    </Card>
                  </li>
                ))}
              </ol>
            )}
          </section>
          <section aria-labelledby="pass-title" className="flex flex-col gap-2">
            <SectionHeading id="pass-title">The pass</SectionHeading>
            {data.pass.length === 0 ? (
              <EmptyState
                title="Nothing is waiting at the pass"
                description="Issues ready for you show up here."
              />
            ) : (
              <ul aria-label="The pass" className="flex flex-col gap-2">
                {data.pass.map((issue) => (
                  <li key={issue.key}>
                    <Card className="flex items-center gap-2 p-3">
                      <IssueButton
                        issue={issue}
                        selected={issue.key === selected}
                        onSelect={select}
                      />
                      <Chip tone="warning">
                        {issue.pr_count === 1 ? "1 PR" : `${issue.pr_count} PRs`}
                      </Chip>
                      <span className="text-label text-ink-muted">
                        {issue.waiting_seconds === null
                          ? "—"
                          : formatSeconds(issue.waiting_seconds)}
                      </span>
                      <Link
                        to={`/pass/${issue.key}`}
                        aria-label={`Open the pass of ${issue.key}`}
                        className="text-label text-status-running underline"
                      >
                        Pass
                      </Link>
                    </Card>
                  </li>
                ))}
              </ul>
            )}
          </section>
        </div>
        <section aria-labelledby="burners-title" className="flex flex-col gap-2">
          <SectionHeading id="burners-title">Burners</SectionHeading>
          {data.burners.length === 0 ? (
            <EmptyState
              title="No stations yet"
              description="The brigade shows up here once the kitchen is set up."
            />
          ) : (
            <ul aria-label="Burners" className="flex flex-col gap-2">
              {data.burners.map((burner) => (
                <li key={burner.agent}>
                  <Card className="flex items-center gap-3 p-3">
                    <Ember
                      state={stationEmberState(burner.state)}
                      station={burner.role}
                      size={40}
                      label={`${burner.agent}: ${STATE_LABEL[burner.state]}`}
                    />
                    <div className="flex min-w-0 flex-1 flex-col gap-1">
                      <div className="flex items-center gap-2">
                        <span className="text-body-sm font-semibold">{burner.agent}</span>
                        <Chip tone={STATE_TONE[burner.state]}>{STATE_LABEL[burner.state]}</Chip>
                        {burner.on_burner_seconds === null ? null : (
                          <span className="text-label text-ink-muted">
                            {formatSeconds(burner.on_burner_seconds)}
                          </span>
                        )}
                      </div>
                      {burner.issue === null ? (
                        <span className="text-label text-ink-muted">Nothing on the burner</span>
                      ) : (
                        <div className="flex">
                          <IssueButton
                            issue={burner.issue}
                            selected={burner.issue.key === selected}
                            onSelect={select}
                          />
                        </div>
                      )}
                    </div>
                  </Card>
                </li>
              ))}
            </ul>
          )}
        </section>
      </div>
    );
  }

  return (
    <main className="flex h-full min-h-0 flex-col gap-4 overflow-y-auto p-4">
      <header className="flex flex-wrap items-center gap-3">
        <PageTitle>Service</PageTitle>
        {projects.length > 0 ? (
          <fieldset aria-label="Project" className="m-0 flex min-w-0 flex-wrap gap-2 border-0 p-0">
            <Button
              size="sm"
              aria-pressed={project === null}
              onClick={() => setParam("project", null)}
            >
              All projects
            </Button>
            {projects.map((p) => (
              <Button
                key={p.name}
                size="sm"
                aria-pressed={project === p.name}
                onClick={() => setParam("project", p.name)}
              >
                {p.name}
              </Button>
            ))}
          </fieldset>
        ) : null}
      </header>
      {data === undefined ? null : (
        <fieldset aria-label="Today" className="m-0 flex min-w-0 gap-3 border-0 p-0">
          <Chip>Served {data.today.served}</Chip>
          <Chip>Sent back {data.today.sent_back}</Chip>
          <Chip tone={data.today.burned > 0 ? "failed" : "neutral"}>
            Burned {data.today.burned}
          </Chip>
        </fieldset>
      )}
      {board_}
      {selected === null ? null : (
        <IssueDetail
          issueKey={selected}
          issue={known}
          handler={handler}
          onClose={() => setParam("issue", null)}
        />
      )}
    </main>
  );
}
