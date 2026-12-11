import { buildPath, type components, keys } from "@fogon/fogond-client";
import {
  Button,
  Card,
  EmptyState,
  formatCount,
  PathText,
  Skeleton,
  TerminalTail,
  Timestamp,
} from "@fogon/ui";
import { useQuery } from "@tanstack/react-query";
import { Link } from "react-router";
import { useConnectionState, useFogond } from "../../app/connection.tsx";
import { FogondErrorNotice } from "../../app/errors.tsx";
import { TerminalAction } from "./actions.tsx";
import { LINE_ERRORS } from "./shared.tsx";

/*
 * One way to watch a station (Andrew's LiveLine): the Watching panel beside the line and the station's own page are
 * the same anatomy at two sizes, built from these pieces. The numbered log in the well with the cursor while it
 * cooks, the files it touched, and the note that only the Chief of Staff takes orders.
 */

export type StationActions = {
  agent: string;
  run: string | null;
  issue: string | null;
  actions: components["schemas"]["ActionLine"][];
  files_touched: string[];
};

/** The station's current or latest run: its action log and the files it touched (`GET /v1/line/{agent}/actions`). */
export function useStationActions(agent: string) {
  const client = useFogond();
  const connection = useConnectionState();
  const ready = connection.kind === "connected" && !connection.setupMode;
  return useQuery({
    queryKey: keys.lineActions(agent),
    queryFn: () => client.get<StationActions>(buildPath(["line", agent, "actions"])),
    enabled: ready,
  });
}

/**
 * The station's log in the well, numbered, with the cursor while it cooks: its last `tail` lines beside the line,
 * the whole log on its page (where each line also says when). Loading, a station that has not run, and a failed read
 * keep the well's place.
 */
export function WatchLog({
  agent,
  query,
  cooking,
  tail,
  times = false,
}: {
  agent: string;
  query: ReturnType<typeof useStationActions>;
  cooking: boolean;
  /** How many of the newest lines to show; all of them without it. */
  tail?: number;
  /** Print each line's time at its end (the page has the room). */
  times?: boolean;
}) {
  if (query.isError) {
    return (
      <FogondErrorNotice
        error={query.error}
        onRetry={() => void query.refetch()}
        words={LINE_ERRORS}
      />
    );
  }
  const data = query.data;
  if (data === undefined) {
    return (
      <div aria-busy="true" className="flex flex-col gap-2">
        <span className="sr-only">Loading the log</span>
        <Skeleton className="h-48 rounded-control" />
      </div>
    );
  }
  if (data.run === null) {
    return (
      <EmptyState
        variant="inline"
        title="No run to show yet"
        description="This station has not run since the daemon started."
      />
    );
  }
  const lines = tail === undefined ? data.actions : data.actions.slice(-tail);
  if (lines.length === 0) {
    return (
      <EmptyState
        variant="inline"
        title="No actions yet"
        description="Its steps show up here as it works."
      />
    );
  }
  return (
    <TerminalTail
      label={`Log of ${agent}`}
      lines={lines.map((line) => ({
        id: line.seq,
        text: <TerminalAction text={line.text} failed={line.failed} />,
        failed: line.failed,
        ...(times && line.at !== null ? { meta: <Timestamp at={line.at} format="time" /> } : {}),
      }))}
      numbered
      live={cooking}
    />
  );
}

/** The files the run touched, in mono, cut from the start; with how many times each was edited when counted. */
export function FilesTouched({
  files,
  edits,
  label,
}: {
  files: readonly string[];
  /** Edits per file (`editCounts`); without it, the paths only. */
  edits?: ReadonlyMap<string, number>;
  label: string;
}) {
  return (
    <ul aria-label={label} className="flex flex-col gap-1.5">
      {files.map((file) => {
        const count = edits?.get(file) ?? 0;
        return (
          <li key={file} className="flex min-w-0 items-baseline justify-between gap-3">
            <PathText path={file} className="min-w-0 text-body-sm text-ink-muted" />
            {count === 0 ? null : (
              <span className="shrink-0 text-label text-ink-faint tabular-nums">
                {`${formatCount(count)} ${count === 1 ? "edit" : "edits"}`}
              </span>
            )}
          </li>
        );
      })}
    </ul>
  );
}

/** Watching is read-only: the reminder, and the one way to change something (the Chief of Staff's chat). */
export function OrdersNote({ project, className }: { project?: string; className?: string }) {
  return (
    <Card variant="panel" className={`flex flex-col gap-3 ${className ?? ""}`}>
      <p className="text-body-sm text-ink-muted">
        You can watch any station, but only the Chief of Staff takes orders. That keeps the brigade
        from getting mixed signals.
      </p>
      <Button asChild size="lg" className="w-full">
        <Link to={project === undefined ? "/chat" : `/chat/${encodeURIComponent(project)}`}>
          Ask the Chief of Staff about this
        </Link>
      </Button>
    </Card>
  );
}
