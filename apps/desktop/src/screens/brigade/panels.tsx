import {
  Card,
  Chip,
  CodeBlock,
  EmptyState,
  InlineCode,
  levelLabel,
  Notice,
  Section,
  StationAvatar,
  stationName,
  Tag,
  Timestamp,
  tierLabel,
} from "@fogon/ui";
import { BookOpen, ShieldCheck } from "lucide-react";
import type { ReactNode } from "react";
import { SafeText } from "../chat/SafeText.tsx";
import { groupPermissions } from "./permissions.ts";
import { type Detail, roleName } from "./shared.tsx";

/** The most bytes of a recipe or a provider config shown: 64 KiB (N4). */
const MAX_BYTES = 65_536;

/** Cuts `text` to `MAX_BYTES` of UTF-8, never in the middle of a character. */
export function cut(text: string): { text: string; truncated: boolean } {
  const bytes = new TextEncoder().encode(text);
  if (bytes.length <= MAX_BYTES) {
    return { text, truncated: false };
  }
  const head = new TextDecoder().decode(bytes.slice(0, MAX_BYTES)).replace(/�+$/u, "");
  return { text: head, truncated: true };
}

function Truncated({ show }: { show: boolean }) {
  return show ? (
    <Chip size="sm" tone="warning">
      Truncated at 64 KiB
    </Chip>
  ) : null;
}

/** The measure of the panels that read as rows (personality, skills, memory): they do not run across a wide pane. */
const ROWS_MEASURE = "max-w-4xl";

/** Recipe: the role's ROLE.md as the role pack has it, line-numbered in the well, inert text. */
export function RecipePanel({ recipe }: { recipe: string }) {
  const text = cut(recipe);
  return (
    <div className="flex min-w-0 flex-col gap-3">
      <div className="flex flex-wrap items-center justify-between gap-x-4 gap-y-2">
        <p className="text-body-sm text-ink-muted">
          <InlineCode text="How this station works: the role's `ROLE.md`, from the role pack built into fogond." />
        </p>
        <Truncated show={text.truncated} />
      </div>
      <CodeBlock code={text.text} lineNumbers wrap copy copyLabel="Copy the recipe" />
    </div>
  );
}

/** Permissions: the rules grouped by kind as tags, where each comes from, and the provider's generated settings. */
export function PermissionsPanel({ station }: { station: Detail }) {
  const groups = groupPermissions(station.permissions);
  const config = cut(JSON.stringify(station.provider_config, null, 2) ?? "");
  return (
    <div className="@container flex min-w-0 flex-col gap-8">
      <div className="flex items-start gap-3 rounded-control border border-status-completed/25 bg-status-completed/8 px-4 py-3">
        <ShieldCheck
          aria-hidden
          size={16}
          strokeWidth={1.75}
          className="mt-0.5 shrink-0 text-status-completed"
        />
        <p className="text-body-sm text-ink-foreground">
          <span className="font-semibold">Enforced by the provider, not by the prompt. </span>
          <InlineCode text="`fogon permissions install` writes these rules into the station's settings, and Fogón's guard checks each of its tool calls against them." />
        </p>
      </div>
      {groups.length === 0 ? (
        <EmptyState title="No rules" description="This role's policy holds no rules." />
      ) : (
        <div className="gap-x-12 @2xl:columns-2">
          {groups.map((group) => (
            <Section
              key={group.key}
              // Columns, not a grid: a short group does not leave a hole beside a long one.
              className="mb-7 break-inside-avoid"
              title={group.title}
              count={group.sources.reduce((n, s) => n + s.items.length, 0)}
            >
              <div className="flex flex-col gap-3">
                {group.sources.map((from) => (
                  <div key={from.source} className="flex flex-col gap-2">
                    {from.label !== null && (
                      <p className="text-label text-ink-faint">{from.label}</p>
                    )}
                    <ul className="flex flex-wrap gap-1.5">
                      {from.items.map((item) => (
                        <li key={item.rule} className="min-w-0">
                          <Tag tone={group.tone} title={item.rule} className="max-w-full">
                            <span className="truncate">{item.value}</span>
                          </Tag>
                        </li>
                      ))}
                    </ul>
                  </div>
                ))}
              </div>
            </Section>
          ))}
        </div>
      )}
      <Section
        title={`Generated for ${station.provider}`}
        description={
          <InlineCode text="The station's `settings.json` as `fogon permissions install` writes it, without its environment." />
        }
        actions={<Truncated show={config.truncated} />}
      >
        <CodeBlock code={config.text} copy copyLabel="Copy the settings" />
      </Section>
    </div>
  );
}

const LEVELS = ["low", "medium", "high"] as const;

/**
 * A personality knob, read-only: three steps filled up to the value in Flame, and the value in words. It is a
 * meter, not a control (fogond serves the brigade read-only, D59).
 */
function LevelMeter({ label, value }: { label: string; value: string }) {
  const step = LEVELS.indexOf(value as (typeof LEVELS)[number]) + 1;
  return (
    // biome-ignore lint/a11y/useSemanticElements: three read-only steps drawn as segments; a native meter draws a different bar in every webview.
    <div
      role="meter"
      aria-label={label}
      aria-valuemin={1}
      aria-valuemax={LEVELS.length}
      aria-valuenow={step}
      aria-valuetext={levelLabel(value)}
      className="flex shrink-0 items-center gap-3"
    >
      <span aria-hidden className="flex gap-1">
        {LEVELS.map((level, index) => (
          <span
            key={level}
            className={`h-2 w-8 rounded-chip ${index < step ? "bg-primary" : "bg-surface-raised ring-1 ring-line-control ring-inset"}`}
          />
        ))}
      </span>
      <span aria-hidden className="w-16 text-body font-semibold text-ink-foreground">
        {levelLabel(value)}
      </span>
    </div>
  );
}

function Knob({ title, hint, value }: { title: string; hint: string; value: string }) {
  return (
    <li className="flex flex-wrap items-center justify-between gap-x-8 gap-y-3 px-5 py-4">
      <div className="flex min-w-0 flex-col gap-0.5">
        <p className="text-body font-semibold text-ink-foreground">{title}</p>
        <p className="text-body-sm text-ink-muted">{hint}</p>
      </div>
      <LevelMeter label={title} value={value} />
    </li>
  );
}

/** Personality: autonomy and verbosity as read-only meters (strictness is not served in v1). */
export function PersonalityPanel({ personality }: { personality: Detail["personality"] }) {
  return (
    <Card padding="none" className={ROWS_MEASURE}>
      <ul className="divide-y divide-line-divider">
        <Knob
          title="Autonomy"
          hint="How much it decides alone before asking the Chief of Staff"
          value={personality.autonomy}
        />
        <Knob
          title="Verbosity"
          hint="How much it explains in its messages"
          value={personality.verbosity}
        />
      </ul>
    </Card>
  );
}

function Names({ items, leading }: { items: readonly string[]; leading: ReactNode }) {
  return (
    <Card padding="none">
      <ul className="divide-y divide-line-divider">
        {items.map((item) => (
          <li key={item} className="flex min-h-12 min-w-0 items-center gap-3 px-4 py-2.5">
            {leading}
            <span className="min-w-0 truncate font-mono text-body-sm text-ink-foreground">
              <SafeText text={item} />
            </span>
          </li>
        ))}
      </ul>
    </Card>
  );
}

function None({ children }: { children: string }) {
  return <p className="text-body-sm text-ink-muted">{children}</p>;
}

/** Skills and subagents: the names fogond serves, one row each (no toggles: read-only). */
export function SkillsPanel({ station }: { station: Detail }) {
  if (station.skills.length === 0 && station.subagents.length === 0) {
    return (
      <Card padding="none" className={ROWS_MEASURE}>
        <EmptyState
          title="No skills or subagents"
          description="This station works from its recipe alone. Skills and subagents of its role show up here."
        />
      </Card>
    );
  }
  return (
    <div className={`flex flex-col gap-8 ${ROWS_MEASURE}`}>
      <Section title="Skills" count={station.skills.length}>
        {station.skills.length === 0 ? (
          <None>No skills</None>
        ) : (
          <Names
            items={station.skills}
            leading={
              <BookOpen
                aria-hidden
                size={16}
                strokeWidth={1.75}
                className="shrink-0 text-ink-faint"
              />
            }
          />
        )}
      </Section>
      <Section
        title="Subagents"
        count={station.subagents.length}
        description="They run inside this station."
      >
        {station.subagents.length === 0 ? (
          <None>No subagents</None>
        ) : (
          <Names
            items={station.subagents}
            leading={
              <StationAvatar
                station={station.role}
                agent={station.name}
                size="sm"
                variant="bare"
                motion="still"
              />
            }
          />
        )}
      </Section>
    </div>
  );
}

/** Memory: the role's entries (what it knows first, then what happened, newest first), each with who learned it. */
export function MemoryPanel({ station }: { station: Detail }) {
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
          description="What this role learns and decides shows up here."
        />
      </Card>
    );
  } else {
    body = (
      <Card padding="none">
        <ul className="divide-y divide-line-divider">
          {station.memory.map((entry) => (
            <li key={entry.ref} className="flex min-w-0 flex-col gap-1.5 px-5 py-4">
              <div className="flex min-w-0 items-start gap-3">
                <p className="min-w-0 flex-1 text-body font-semibold break-words text-ink-foreground">
                  <SafeText text={entry.title} />
                </p>
                <Chip size="sm">{tierLabel(entry.tier)}</Chip>
              </div>
              <p className="text-body break-words whitespace-pre-line text-ink-muted">
                <SafeText text={entry.body} />
              </p>
              <Learned entry={entry} />
            </li>
          ))}
        </ul>
      </Card>
    );
  }
  return (
    <div className={`flex flex-col gap-3 ${ROWS_MEASURE}`}>
      <p className="text-body-sm text-ink-muted">
        {`The ${roleName(station)} role's memory: what it knows first, then what happened, newest first.`}
      </p>
      {body}
    </div>
  );
}

/** "Learned by Developer · FOGO-3 · Dec 8, 2026": who, on which task, when; each part only when served. */
function Learned({ entry }: { entry: Detail["memory"][number] }) {
  const parts: { key: string; node: ReactNode }[] = [];
  if (entry.agent !== null) {
    parts.push({ key: "agent", node: `Learned by ${stationName(entry.agent)}` });
  }
  if (entry.task !== null) {
    parts.push({ key: "task", node: <SafeText text={entry.task} /> });
  }
  if (entry.date !== null) {
    parts.push({
      key: "date",
      node: <Timestamp at={entry.date} format="date" className="tabular-nums" />,
    });
  }
  if (parts.length === 0) {
    return null;
  }
  return (
    <p className="flex flex-wrap items-center gap-x-1.5 text-label text-ink-faint">
      {parts.map((part, index) => (
        <span key={part.key} className="contents">
          {index > 0 && <span aria-hidden>·</span>}
          <span>{part.node}</span>
        </span>
      ))}
    </p>
  );
}
