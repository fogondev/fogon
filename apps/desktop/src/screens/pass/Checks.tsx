import type { components } from "@fogon/fogond-client";
import {
  Card,
  EmptyState,
  issueStatusLabel,
  Notice,
  Section,
  StationAvatar,
  StatusBadge,
  stationName,
  Timestamp,
  verdictLabel,
} from "@fogon/ui";

type Pass = components["schemas"]["Pass"];
type Check = Pass["checks"][number];

/** One gate's newest verdict as a card: who checked (its character wearing the verdict), the step, the verdict. */
function CheckCard({ check }: { check: Check }) {
  const verdict = verdictLabel(check.verdict);
  return (
    <li className="flex min-w-0 items-start gap-3 rounded-panel border border-surface-border bg-surface-card p-4">
      {/* Proud and gold when approved, ash when rejected: the badge says it in words. */}
      <StationAvatar
        station={check.station}
        agent={check.station}
        state={verdict.status}
        size="xl"
      />
      <div className="flex min-w-0 flex-1 flex-col gap-0.5">
        <span className="text-body font-semibold text-ink-foreground">
          {issueStatusLabel(check.gate)}
        </span>
        <span className="text-body-sm text-ink-muted">
          {`${stationName(check.station)} · round ${check.pass} · `}
          {check.head === null ? null : (
            <>
              <span className="font-mono" title={check.head}>
                {check.head.slice(0, 7)}
              </span>
              {" · "}
            </>
          )}
          <Timestamp at={check.at} />
        </span>
      </div>
      <StatusBadge size="sm" status={verdict.status} label={verdict.label} />
    </li>
  );
}

/** "What each station checked": the newest verdict of each gate, in workflow order. */
export function Checks({ pass }: { pass: Pass }) {
  return (
    <Section
      title="What each station checked"
      count={pass.checks.length === 0 ? undefined : pass.checks.length}
    >
      {pass.checks_truncated ? (
        <Notice tone="warning" title="Verdicts may be out of date">
          Multica cut the issue's comments, so a newer verdict may be missing.
        </Notice>
      ) : null}
      {pass.checks.length === 0 ? (
        <Card padding="sm">
          <EmptyState
            title="No verdict yet"
            description="Each gate's station leaves its verdict here once it checks the work."
          />
        </Card>
      ) : (
        <ul
          aria-label="What each station checked"
          className="grid grid-cols-[repeat(auto-fill,minmax(min(100%,22rem),1fr))] gap-3"
        >
          {pass.checks.map((check) => (
            <CheckCard key={check.gate} check={check} />
          ))}
        </ul>
      )}
    </Section>
  );
}
