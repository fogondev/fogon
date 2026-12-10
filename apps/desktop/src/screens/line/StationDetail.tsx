import { buildPath, type components, keys, MAX_ACTION_LINES } from "@fogon/fogond-client";
import {
  Breadcrumb,
  EmptyState,
  formatCount,
  IssueLink,
  List,
  ListRow,
  ListSkeleton,
  Page,
  PageHeader,
  Section,
  StationAvatar,
  stationName,
  Timeline,
  type TimelineItem,
} from "@fogon/ui";
import { useQuery } from "@tanstack/react-query";
import { FileCode } from "lucide-react";
import { Link } from "react-router";
import { useConnectionState, useFogond } from "../../app/connection.tsx";
import { ActionIcon, actionParts, editCounts, PathText } from "./actions.tsx";
import { ErrorNotice, issueHref } from "./shared.tsx";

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
  const name = stationName(agent);
  const issue = query.data?.run === null ? null : (query.data?.issue ?? null);

  return (
    <Page
      header={
        <PageHeader
          breadcrumb={
            <Breadcrumb
              items={[{ label: "The line", href: "/line" }, { label: name }]}
              renderLink={({ href, className, children }) => (
                <Link to={href} className={className}>
                  {children}
                </Link>
              )}
            />
          }
          leading={<StationAvatar station={agent} size="xl" />}
          title={name}
          description={
            issue === null ? undefined : (
              <>
                Run on{" "}
                <IssueLink
                  issueKey={issue}
                  href={issueHref(issue)}
                  // A key without a title has no underline of its own on hover.
                  className="decoration-ink-faint underline-offset-4 hover:underline"
                  renderLink={({ href, className, children }) => (
                    <Link to={href} className={className}>
                      {children}
                    </Link>
                  )}
                />
              </>
            )
          }
        />
      }
    >
      <section aria-label={`Station ${agent}`} className="flex min-w-0 flex-col gap-8">
        {query.isError ? (
          <ErrorNotice error={query.error} onRetry={() => void query.refetch()} />
        ) : query.data === undefined ? (
          <ListSkeleton label="Actions" rows={6} leading />
        ) : (
          <Log data={query.data} />
        )}
      </section>
    </Page>
  );
}

/** An action line as a timeline event: the kind's icon, the verb, and its object in mono. */
function timelineItem(line: StationActions["actions"][number]): TimelineItem {
  const parts = actionParts(line.text);
  return {
    id: String(line.seq),
    at: line.at ?? "",
    icon: <ActionIcon kind={parts.kind} />,
    text: (
      <span className={line.failed ? "text-status-failed" : "text-ink-foreground"}>
        {parts.verb}
      </span>
    ),
    ...(parts.object === null
      ? {}
      : { object: parts.object, objectKind: parts.objectKind ?? undefined }),
  };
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
  const edits = editCounts(data.actions.map((a) => a.text));
  const capped = data.actions.length >= MAX_ACTION_LINES;
  return (
    // One column; from 56rem of page width, the files touched stand beside the log.
    <div className="@container">
      <div className="grid min-w-0 grid-cols-1 items-start gap-8 @4xl:grid-cols-[minmax(0,1fr)_17.5rem]">
        <Section
          title="Actions"
          count={data.actions.length}
          description={
            capped ? (
              <span role="status">Showing the newest {formatCount(MAX_ACTION_LINES)} actions</span>
            ) : undefined
          }
          className="max-w-(--fogon-page-max-reading)"
        >
          {data.actions.length === 0 ? (
            <EmptyState title="No actions yet" description="Its steps show up here as it works." />
          ) : (
            <Timeline items={data.actions.map(timelineItem)} />
          )}
        </Section>
        {data.files_touched.length === 0 ? null : (
          <Section
            title="Files touched"
            count={data.files_touched.length}
            className="max-w-(--fogon-page-max-reading) @4xl:sticky @4xl:top-6"
          >
            <List label="Files touched" className="-mx-2">
              {data.files_touched.map((file) => {
                const count = edits.get(file) ?? 0;
                return (
                  <ListRow
                    key={file}
                    leading={
                      <FileCode
                        aria-hidden
                        size={16}
                        strokeWidth={1.75}
                        className="text-ink-faint"
                      />
                    }
                    title={<PathText path={file} />}
                    trailing={
                      count === 0
                        ? undefined
                        : `${formatCount(count)} ${count === 1 ? "edit" : "edits"}`
                    }
                  />
                );
              })}
            </List>
          </Section>
        )}
      </div>
    </div>
  );
}
