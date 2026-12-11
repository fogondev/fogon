import type { components } from "@fogon/fogond-client";
import {
  Card,
  EmptyState,
  issueStatusLabel,
  List,
  ListRow,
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

function CheckRow({ check }: { check: Check }) {
  const verdict = verdictLabel(check.verdict);
  return (
    <ListRow
      // Who checked leads, its character wearing the verdict (proud, or ash when rejected); the badge says it.
      leading={
        <StationAvatar
          station={check.station}
          agent={check.station}
          state={verdict.status}
          size="lg"
        />
      }
      title={issueStatusLabel(check.gate)}
      description={
        <>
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
        </>
      }
      trailing={<StatusBadge size="sm" status={verdict.status} label={verdict.label} />}
    />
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
      <Card padding={pass.checks.length === 0 ? "sm" : "list"}>
        {pass.checks.length === 0 ? (
          <EmptyState
            title="No verdict yet"
            description="Each gate's station leaves its verdict here once it checks the work."
          />
        ) : (
          <List label="What each station checked">
            {pass.checks.map((check) => (
              <CheckRow key={check.gate} check={check} />
            ))}
          </List>
        )}
      </Card>
    </Section>
  );
}
