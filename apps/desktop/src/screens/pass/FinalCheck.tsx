import type { components } from "@fogon/fogond-client";
import {
  Card,
  checkStateLabel,
  criterionLabel,
  DataTable,
  type DataTableColumn,
  EmptyState,
  githubProblem,
  InlineCode,
  mergeabilityLabel,
  Notice,
  OutsideLink,
  Section,
  StatusBadge,
  verdictLabel,
} from "@fogon/ui";
import { openOutside } from "../../app/links.tsx";
import { SafeText } from "../chat/SafeText.tsx";

type Check = components["schemas"]["Check"];
type Verdict = components["schemas"]["Verdict"];
type Criterion = Verdict["criteria"][number];

/** What the verdict says in one sentence, under its badge. */
export function verdictLine(verdict: Verdict): string {
  if (verdict.outcome === "pass") {
    return "Every required check is green, there is no conflict and every criterion has evidence. The merge is yours.";
  }
  if (verdict.outcome === "pending") {
    return "Nothing is wrong yet, but the check has not finished. It reads again by itself.";
  }
  const count = verdict.problems.length;
  return `${count} ${count === 1 ? "thing needs" : "things need"} a fix before it is ready: the agent runs \`fogon check\` and fixes them.`;
}

function evidenceText(criterion: Criterion): string {
  const { evidence } = criterion;
  if (evidence === null) {
    return "Nothing named";
  }
  if (evidence.kind === "test") {
    return `Test ${evidence.text}`;
  }
  if (evidence.kind === "check") {
    return `Check ${evidence.text}`;
  }
  return `Not run: ${evidence.text}`;
}

const COLUMNS: DataTableColumn<Criterion>[] = [
  {
    key: "id",
    header: "Criterion",
    width: "w-28",
    cell: (criterion) => (
      <span className="flex min-w-0 flex-col">
        <span className="font-mono">{criterion.id}</span>
        {criterion.text === null ? null : (
          <span className="truncate text-body-sm text-ink-muted">
            <SafeText text={criterion.text} />
          </span>
        )}
      </span>
    ),
  },
  {
    key: "evidence",
    header: "Evidence",
    grow: true,
    cell: (criterion) => (
      <span className="font-mono text-body-sm">
        <SafeText text={evidenceText(criterion)} />
      </span>
    ),
  },
  {
    key: "result",
    header: "Result",
    width: "w-36",
    cell: (criterion) => <StatusBadge size="sm" {...criterionLabel(criterion.result)} />,
  },
];

function VerdictCard({ verdict }: { verdict: Verdict }) {
  const label = verdictLabel(verdict.outcome);
  const name = `${verdict.repo} #${verdict.number}`;
  const merge = mergeabilityLabel(verdict.mergeability);
  return (
    <li
      aria-label={`Final check of ${name}`}
      className="flex min-w-0 flex-col gap-4 rounded-panel border border-surface-border bg-surface-card px-4.5 py-4"
    >
      <div className="flex min-w-0 flex-wrap items-center gap-x-3 gap-y-2">
        <span className="min-w-0 truncate text-body-lg font-semibold text-ink-foreground tabular-nums">
          {name}
        </span>
        <StatusBadge size="sm" {...label} />
        <span className="ml-auto">
          <OutsideLink href={verdict.url} onOpen={openOutside}>
            {verdict.outcome === "pass" ? "Merge on GitHub" : "Open on GitHub"}
          </OutsideLink>
        </span>
      </div>
      <p className="text-ink-muted">{verdictLine(verdict)}</p>
      {verdict.problems.length === 0 ? null : (
        <Notice tone="failure" title="To fix">
          <ul className="flex flex-col gap-1.5">
            {verdict.problems.map((problem) => (
              <li key={problem.issue}>
                <SafeText text={problem.issue} />
              </li>
            ))}
          </ul>
        </Notice>
      )}
      {verdict.waiting_on.length === 0 ? null : (
        <ul aria-label="Waiting on" className="flex flex-col gap-1 text-ink-muted">
          {verdict.waiting_on.map((what) => (
            <li key={what}>
              <SafeText text={what} />
            </li>
          ))}
        </ul>
      )}
      <ul
        aria-label={`Checks of ${name}`}
        className="flex min-w-0 flex-wrap items-center gap-x-4 gap-y-2"
      >
        {verdict.checks.map((check) => (
          <li key={check.name} className="flex items-center gap-2 text-body">
            <span className="text-ink-foreground">
              <SafeText text={check.name} />
            </span>
            <StatusBadge size="sm" {...checkStateLabel(check.state)} />
          </li>
        ))}
        <li className="flex items-center gap-2 text-body">
          <span className="text-ink-foreground">Merge</span>
          <StatusBadge size="sm" {...merge} />
        </li>
      </ul>
      <DataTable
        surface="card"
        label={`Criteria of ${name}`}
        columns={COLUMNS}
        rows={verdict.criteria}
        rowKey={(criterion) => criterion.id}
        empty={
          <EmptyState
            title="No criteria listed"
            description="The agent lists them in the pull request description before it reports the task done."
          />
        }
      />
    </li>
  );
}

/** Why GitHub cannot be read, as one line; the pull requests section above shows the fix. */
function Unavailable({ reason }: { reason: string | null }) {
  const problem = githubProblem(reason ?? "github_failed");
  return (
    <Notice tone="warning" title="The final check waits for GitHub">
      <p>
        {problem === null ? (
          "The check cannot be read right now."
        ) : (
          <>
            {`${problem.title}. `}
            <InlineCode text={problem.fix} />
          </>
        )}
      </p>
    </Notice>
  );
}

/**
 * The final check of the issue's open pull requests (D102): the one verdict `fogon check` gives, shown here. The app
 * does not merge from it: a passing pull request links to GitHub, where the human merges.
 */
export function FinalCheck({ check }: { check: Check }) {
  const unavailable = check.github === "unavailable";
  return (
    <Section title="Final check" count={unavailable ? undefined : check.verdicts.length}>
      {unavailable ? (
        <Unavailable reason={check.github_reason} />
      ) : check.verdicts.length === 0 ? (
        <Card padding="none">
          <EmptyState
            title="Nothing to check yet"
            description="The check runs on the open pull request once the agent links it to the issue."
          />
        </Card>
      ) : (
        <ul aria-label="Final check" className="grid grid-cols-1 gap-3">
          {check.verdicts.map((verdict) => (
            <VerdictCard key={`${verdict.repo}#${verdict.number}`} verdict={verdict} />
          ))}
        </ul>
      )}
    </Section>
  );
}
