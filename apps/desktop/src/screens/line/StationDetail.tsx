import { Ember } from "@fogon/brand";
import { buildPath, type components, keys, MAX_ACTION_LINES } from "@fogon/fogond-client";
import { EmptyState, SectionHeading, Skeleton } from "@fogon/ui";
import { useQuery } from "@tanstack/react-query";
import { Link } from "react-router";
import { useConnectionState, useFogond } from "../../app/connection.tsx";
import { SafeText } from "../chat/SafeText.tsx";
import { ErrorNotice, timeOf } from "./shared.tsx";

type StationActions = {
  agent: string;
  run: string | null;
  issue: string | null;
  actions: components["schemas"]["ActionLine"][];
  files_touched: string[];
};

/** The full action log of an agent's current or latest run, and the files it touched. */
export function StationDetail({ agent }: { agent: string }) {
  const client = useFogond();
  const connection = useConnectionState();
  const ready = connection.kind === "connected" && !connection.setupMode;
  const query = useQuery({
    queryKey: keys.lineActions(agent),
    queryFn: () => client.get<StationActions>(buildPath(["line", agent, "actions"])),
    enabled: ready,
  });

  return (
    <section aria-label={`Station ${agent}`} className="flex flex-col gap-4">
      <div className="flex items-center gap-3">
        <Ember station={agent} size={40} label={agent} />
        <SectionHeading>{agent}</SectionHeading>
        <Link to="/line" className="ml-auto text-body-sm text-status-running underline">
          Back to the line
        </Link>
      </div>
      {query.isError ? (
        <ErrorNotice error={query.error} onRetry={() => void query.refetch()} />
      ) : query.data === undefined ? (
        <Skeleton className="h-24 w-full" />
      ) : (
        <Log data={query.data} />
      )}
    </section>
  );
}

function Log({ data }: { data: StationActions }) {
  if (data.run === null) {
    return (
      <EmptyState
        title="No run to show yet"
        description="This station has not run since the daemon started."
      />
    );
  }
  return (
    <>
      {data.issue === null ? null : (
        <p className="text-body-sm text-ink-foreground">
          <SafeText text={data.issue} />
        </p>
      )}
      {data.actions.length >= MAX_ACTION_LINES ? (
        <p role="status" className="text-label text-ink-muted">
          Showing the newest 2,000 actions
        </p>
      ) : null}
      <ol aria-label="Actions" className="flex flex-col gap-1 text-body-sm">
        {data.actions.map((a) => (
          <li key={a.seq} className="flex gap-3">
            <time className="shrink-0 text-label text-ink-muted">{timeOf(a.at)}</time>
            <span className={a.failed ? "text-status-failed" : "text-ink-foreground"}>
              <SafeText text={a.text} />
            </span>
          </li>
        ))}
      </ol>
      {data.files_touched.length === 0 ? null : (
        <div>
          <SectionHeading>Files touched</SectionHeading>
          <ul className="mt-2 flex flex-col gap-1">
            {data.files_touched.map((f) => (
              <li key={f}>
                <code className="font-mono text-body-sm">{f}</code>
              </li>
            ))}
          </ul>
        </div>
      )}
    </>
  );
}
