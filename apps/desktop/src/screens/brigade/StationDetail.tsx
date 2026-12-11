import { buildPath, type components, keys } from "@fogon/fogond-client";
import {
  Breadcrumb,
  Card,
  Chip,
  CodeBlock,
  DataTable,
  type DataTableColumn,
  Disclosure,
  EmptyState,
  InlineCode,
  KeyValue,
  levelLabel,
  Notice,
  Page,
  PageHeader,
  permissionSourceLabel,
  Section,
  Skeleton,
  StationAvatar,
  stationName,
  Timestamp,
  tierLabel,
} from "@fogon/ui";
import { useQuery } from "@tanstack/react-query";
import type { ReactNode } from "react";
import { useConnectionState, useFogond } from "../../app/connection.tsx";
import { FogondErrorNotice } from "../../app/errors.tsx";
import { routerLink } from "../../app/links.tsx";
import { SafeText } from "../chat/SafeText.tsx";
import { BRIGADE_ERRORS } from "./errors.tsx";
import { displayName } from "./shared.tsx";

type Detail = components["schemas"]["StationDetail"];
type Permission = Detail["permissions"][number];

/** The most characters of a recipe or a provider config shown: 64 KiB (N4). */
const MAX_BYTES = 65_536;

/** Cuts `text` to `MAX_BYTES` of UTF-8, never in the middle of a character. */
function cut(text: string): { text: string; truncated: boolean } {
  const bytes = new TextEncoder().encode(text);
  if (bytes.length <= MAX_BYTES) {
    return { text, truncated: false };
  }
  const head = new TextDecoder().decode(bytes.slice(0, MAX_BYTES)).replace(/�+$/u, "");
  return { text: head, truncated: true };
}

/** One label column for every key-value list of the page, so their values line up from section to section. */
const LABELS = "grid-cols-[minmax(0,13rem)_minmax(0,1fr)]";

/** One station: its setup, personality and memory, and everything technical behind one closed Advanced. */
export function StationDetail({ agent }: { agent: string }) {
  const client = useFogond();
  const connection = useConnectionState();
  const ready = connection.kind === "connected" && !connection.setupMode;
  const query = useQuery({
    queryKey: keys.brigadeAgent(agent),
    queryFn: () => client.get<Detail>(buildPath(["brigade", agent])),
    enabled: ready,
  });
  const station = query.data;
  const title = station === undefined ? stationName(agent) : displayName(station);
  return (
    <Page
      width="reading"
      header={
        <PageHeader
          breadcrumb={
            <Breadcrumb
              items={[{ label: "Brigade", href: "/brigade" }, { label: title }]}
              renderLink={routerLink}
            />
          }
          leading={<StationAvatar station={station?.role ?? agent} agent={agent} size="xl" />}
          title={title}
          description={
            station?.tagline === null || station?.tagline === undefined ? undefined : (
              <SafeText text={station.tagline} />
            )
          }
        />
      }
    >
      {query.isError ? (
        <FogondErrorNotice
          error={query.error}
          onRetry={() => void query.refetch()}
          words={BRIGADE_ERRORS}
        />
      ) : station === undefined ? (
        <Loading />
      ) : (
        <Body station={station} />
      )}
    </Page>
  );
}

function Loading() {
  return (
    <div aria-busy="true" className="flex flex-col gap-3">
      <Skeleton className="h-4 w-1/4" />
      <Skeleton className="h-3 w-2/3" />
      <Skeleton className="h-3 w-1/2" />
      <Skeleton className="h-3 w-3/5" />
    </div>
  );
}

function Body({ station }: { station: Detail }) {
  return (
    <>
      <Section title="Setup" description={<InlineCode text="Change it in `factory.yaml`." />}>
        <KeyValue
          className={LABELS}
          items={[
            // A single-role station is named after its role: the title says it already.
            ...(stationName(station.role) === displayName(station)
              ? []
              : [{ label: "Role", value: stationName(station.role) }]),
            { label: "Provider", value: station.provider },
            { label: "Runtime", value: station.runtime },
          ]}
        />
      </Section>
      <Personality personality={station.personality} />
      <Memory station={station} />
      <Advanced station={station} />
    </>
  );
}

function Personality({ personality }: { personality: Detail["personality"] }) {
  return (
    <Section title="Personality">
      <KeyValue
        className={LABELS}
        items={[
          {
            label: "Autonomy",
            hint: "How much it decides alone before asking the Chief of Staff",
            value: levelLabel(personality.autonomy),
          },
          {
            label: "Verbosity",
            hint: "How much it explains in its messages",
            value: levelLabel(personality.verbosity),
          },
          {
            label: "Strictness",
            hint: "How demanding its verdicts are",
            value: levelLabel(personality.strictness),
          },
        ]}
      />
    </Section>
  );
}

function Memory({ station }: { station: Detail }) {
  let body: ReactNode;
  if (station.memory_status === "missing") {
    body = (
      <Card padding="none">
        <EmptyState
          title="No memory database yet"
          description="The brigade writes one when it records its first decision."
        />
      </Card>
    );
  } else if (station.memory_status === "unreadable") {
    body = (
      <Notice tone="warning" title="The memory database cannot be read">
        fogond opens it read-only, and this file either cannot be opened that way or was written by
        a version this build does not know.
      </Notice>
    );
  } else if (station.memory.length === 0) {
    body = (
      <Card padding="none">
        <EmptyState
          title="No memory entries yet"
          description="What this station learns and decides shows up here."
        />
      </Card>
    );
  } else {
    body = (
      <ul className="flex flex-col divide-y divide-surface-border">
        {station.memory.map((entry) => (
          <li key={entry.ref} className="flex min-w-0 flex-col gap-1 py-3 first:pt-0 last:pb-0">
            <div className="flex min-w-0 items-baseline gap-2">
              <span className="min-w-0 flex-1 text-body font-medium text-ink-foreground">
                <SafeText text={entry.title} />
              </span>
              <Chip size="sm">{tierLabel(entry.tier)}</Chip>
              {entry.date !== null && (
                <Timestamp
                  at={entry.date}
                  format="date"
                  className="shrink-0 text-label text-ink-faint tabular-nums"
                />
              )}
            </div>
            <p className="text-body break-words text-ink-muted">
              <SafeText text={entry.body} />
            </p>
            {entry.agent === null && entry.task === null ? null : (
              <p className="text-body-sm text-ink-faint">
                {entry.agent === null ? null : stationName(entry.agent)}
                {entry.agent !== null && entry.task !== null ? " · " : null}
                {entry.task === null ? null : <SafeText text={entry.task} />}
              </p>
            )}
          </li>
        ))}
      </ul>
    );
  }
  return <Section title="Memory">{body}</Section>;
}

function Truncated({ show }: { show: boolean }) {
  return show ? (
    <Chip size="sm" tone="warning">
      Truncated at 64 KiB
    </Chip>
  ) : undefined;
}

function None() {
  return <span className="text-ink-muted">None</span>;
}

function Names({ items }: { items: string[] }) {
  if (items.length === 0) {
    return <None />;
  }
  return (
    <span className="flex flex-wrap gap-1.5">
      {items.map((item) => (
        <Chip key={item} size="sm">
          <SafeText text={item} />
        </Chip>
      ))}
    </span>
  );
}

const PERMISSION_COLUMNS: readonly DataTableColumn<Permission>[] = [
  {
    key: "rule",
    header: "Rule",
    grow: true,
    cell: (p) => <code className="font-mono text-label">{p.rule}</code>,
  },
  {
    key: "source",
    header: "Source",
    width: "w-32",
    cell: (p) => <span className="text-ink-muted">{permissionSourceLabel(p.source)}</span>,
  },
];

function Advanced({ station }: { station: Detail }) {
  const recipe = cut(station.recipe);
  const config = cut(JSON.stringify(station.provider_config, null, 2) ?? "");
  return (
    <Disclosure
      title="Advanced"
      description="Recipe, permissions, provider config, skills and subagents"
    >
      <div className="flex flex-col gap-8 pt-2">
        <Section
          title="Recipe"
          description="The role's ROLE.md."
          actions={<Truncated show={recipe.truncated} />}
        >
          <CodeBlock code={recipe.text} wrap height="bounded">
            <SafeText text={recipe.text} />
          </CodeBlock>
        </Section>
        <Section
          title="Permissions"
          count={station.permissions.length}
          description={<InlineCode text="What `fogon permissions install` writes for this role." />}
        >
          {station.permissions.length === 0 ? (
            <p className="text-body">
              <None />
            </p>
          ) : (
            <DataTable
              surface="card"
              label="Permissions"
              columns={PERMISSION_COLUMNS}
              rows={station.permissions}
              rowKey={(p) => `${p.source}/${p.rule}`}
            />
          )}
        </Section>
        <Section
          title="Provider config"
          description="The role's generated settings.json, without its environment."
          actions={<Truncated show={config.truncated} />}
        >
          <CodeBlock code={config.text} height="bounded" />
        </Section>
        <Section title="Skills and subagents">
          <KeyValue
            className={LABELS}
            items={[
              { label: "Skills", value: <Names items={station.skills} /> },
              { label: "Subagents", value: <Names items={station.subagents} /> },
            ]}
          />
        </Section>
      </div>
    </Disclosure>
  );
}
