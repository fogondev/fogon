import { Ember } from "@fogon/brand";
import { buildPath, type components, keys } from "@fogon/fogond-client";
import { Chip, SectionHeading, Skeleton } from "@fogon/ui";
import { useQuery } from "@tanstack/react-query";
import type { ReactNode } from "react";
import { Link } from "react-router";
import { useConnectionState, useFogond } from "../../app/connection.tsx";
import { SafeText } from "../chat/SafeText.tsx";
import { BrigadeError } from "./errors.tsx";

type Detail = components["schemas"]["StationDetail"];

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

const date = (at: string | null): string => {
  const d = at === null ? null : new Date(at);
  return d === null || Number.isNaN(d.getTime()) ? "" : d.toLocaleDateString();
};

/** One station: personality, memory, and everything technical under one collapsed Advanced section. */
export function StationDetail({ agent }: { agent: string }) {
  const client = useFogond();
  const connection = useConnectionState();
  const ready = connection.kind === "connected" && !connection.setupMode;
  const query = useQuery({
    queryKey: keys.brigadeAgent(agent),
    queryFn: () => client.get<Detail>(buildPath(["brigade", agent])),
    enabled: ready,
  });
  return (
    <section aria-label={`Station ${agent}`} className="flex flex-col gap-6">
      <Link to="/brigade" className="text-body-sm text-status-running underline">
        Back to the brigade
      </Link>
      {query.isError ? (
        <BrigadeError error={query.error} onRetry={() => void query.refetch()} />
      ) : query.data === undefined ? (
        <Skeleton className="h-32 w-full" />
      ) : (
        <Body station={query.data} />
      )}
    </section>
  );
}

function Body({ station }: { station: Detail }) {
  return (
    <>
      <div className="flex items-center gap-3">
        <Ember station={station.name} size={40} />
        <div className="flex flex-col gap-1">
          <SectionHeading>
            <SafeText text={station.display_name ?? station.name} />
          </SectionHeading>
          {station.tagline === null ? null : (
            <p className="text-body-sm text-ink-muted">
              <SafeText text={station.tagline} />
            </p>
          )}
        </div>
        <div className="ml-auto flex gap-2">
          <Chip>{station.role}</Chip>
          <Chip>{station.provider}</Chip>
          <Chip>{station.runtime}</Chip>
        </div>
      </div>
      <Personality personality={station.personality} />
      <Memory station={station} />
      <Advanced station={station} />
    </>
  );
}

function Personality({ personality }: { personality: Detail["personality"] }) {
  const knobs: [string, string | null][] = [
    ["Autonomy", personality.autonomy],
    ["Verbosity", personality.verbosity],
    ["Strictness", personality.strictness],
  ];
  return (
    <section aria-label="Personality" className="flex flex-col gap-2">
      <SectionHeading>Personality</SectionHeading>
      <dl className="flex gap-8 text-body-sm">
        {knobs.map(([label, value]) => (
          <div key={label} className="flex flex-col">
            <dt className="text-label text-ink-muted">{label}</dt>
            <dd className="text-ink-foreground">{value ?? "not set"}</dd>
          </div>
        ))}
      </dl>
    </section>
  );
}

function Memory({ station }: { station: Detail }) {
  let body: ReactNode;
  if (station.memory_status === "missing") {
    body = <p className="text-body-sm text-ink-muted">No memory database yet</p>;
  } else if (station.memory_status === "unreadable") {
    body = <p className="text-body-sm text-status-warning">The memory database cannot be read</p>;
  } else if (station.memory.length === 0) {
    body = <p className="text-body-sm text-ink-muted">No memory entries yet</p>;
  } else {
    body = (
      <ul className="flex flex-col divide-y divide-surface-border">
        {station.memory.map((entry) => (
          <li key={entry.ref} className="flex flex-col gap-1 py-2 text-body-sm">
            <div className="flex flex-wrap items-center gap-2">
              <Chip>{entry.tier}</Chip>
              <span className="font-medium text-ink-foreground">
                <SafeText text={entry.title} />
              </span>
              <span className="text-label text-ink-faint">{date(entry.date)}</span>
            </div>
            <p className="text-ink-muted">
              <SafeText text={entry.body} />
            </p>
            {entry.agent === null && entry.task === null ? null : (
              <p className="text-label text-ink-faint">
                {entry.agent === null ? null : <SafeText text={entry.agent} />}
                {entry.agent !== null && entry.task !== null ? " · " : null}
                {entry.task === null ? null : <SafeText text={entry.task} />}
              </p>
            )}
          </li>
        ))}
      </ul>
    );
  }
  return (
    <section aria-label="Memory" className="flex flex-col gap-2">
      <SectionHeading>Memory</SectionHeading>
      {body}
    </section>
  );
}

function Truncated({ show }: { show: boolean }) {
  return show ? <p className="text-label text-status-warning">Truncated at 64 KiB</p> : null;
}

function None({ items }: { items: string[] }) {
  return items.length === 0 ? <p className="text-body-sm text-ink-muted">None</p> : null;
}

function Advanced({ station }: { station: Detail }) {
  const recipe = cut(station.recipe);
  const config = cut(JSON.stringify(station.provider_config, null, 2) ?? "");
  return (
    <details className="flex flex-col gap-4">
      <summary className="cursor-pointer text-body-lg font-semibold text-ink-foreground">
        Advanced
      </summary>
      <div className="mt-4 flex flex-col gap-6">
        <section className="flex flex-col gap-2">
          <SectionHeading>Recipe</SectionHeading>
          <Truncated show={recipe.truncated} />
          <section
            aria-label="Recipe"
            className="max-h-96 overflow-auto text-body-sm text-ink-foreground"
          >
            <SafeText text={recipe.text} />
          </section>
        </section>
        <section className="flex flex-col gap-2">
          <SectionHeading>Permissions</SectionHeading>
          {station.permissions.length === 0 ? (
            <p className="text-body-sm text-ink-muted">None</p>
          ) : (
            <ul className="flex flex-col gap-1">
              {station.permissions.map((p) => (
                <li key={`${p.source}/${p.rule}`} className="flex items-center gap-3 text-body-sm">
                  <code className="font-mono text-ink-foreground">{p.rule}</code>
                  <span className="text-label text-ink-muted">{p.source}</span>
                </li>
              ))}
            </ul>
          )}
        </section>
        <section className="flex flex-col gap-2">
          <SectionHeading>Provider config</SectionHeading>
          <Truncated show={config.truncated} />
          <pre className="max-h-96 overflow-auto font-mono text-body-sm text-ink-foreground">
            {config.text}
          </pre>
        </section>
        <section className="flex flex-col gap-2">
          <SectionHeading>Skills</SectionHeading>
          <None items={station.skills} />
          {station.skills.map((s) => (
            <p key={s} className="text-body-sm">
              <SafeText text={s} />
            </p>
          ))}
        </section>
        <section className="flex flex-col gap-2">
          <SectionHeading>Subagents</SectionHeading>
          <None items={station.subagents} />
          {station.subagents.map((s) => (
            <p key={s} className="text-body-sm">
              <SafeText text={s} />
            </p>
          ))}
        </section>
      </div>
    </details>
  );
}
