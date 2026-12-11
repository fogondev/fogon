import { buildPath } from "@fogon/fogond-client";
import { Button, Card, Chip, List, ListRow, problemKindLabel, Section, Timestamp } from "@fogon/ui";
import { useMutation, useQueryClient } from "@tanstack/react-query";
import { useFogond } from "../../app/connection.tsx";
import { type Problem, useOpenProblems } from "../../app/problems.tsx";
import { ActionError } from "../pass/errors.tsx";

function ProblemRow({ problem, showProject }: { problem: Problem; showProject: boolean }) {
  const client = useFogond();
  const queryClient = useQueryClient();
  const resolve = useMutation({
    mutationFn: () => client.post<Problem>(buildPath(["problems", problem.id, "resolve"]), {}),
    onSuccess: () => queryClient.invalidateQueries({ queryKey: ["fogond", "problems"] }),
  });
  return (
    <ListRow
      title={<span className="font-medium">{problem.summary}</span>}
      description={
        <>
          {showProject ? `${problem.project} · ` : ""}
          {problem.count === 1 ? "reported once" : `reported ${problem.count} times`}
          {" · last "}
          <Timestamp at={problem.last_seen_at} />
        </>
      }
      leading={<Chip size="sm">{problemKindLabel(problem.kind)}</Chip>}
      trailing={
        <Button
          size="sm"
          disabled={resolve.isPending}
          aria-label={`Resolve: ${problem.summary}`}
          onClick={() => resolve.mutate()}
        >
          Resolve
        </Button>
      }
      body={
        resolve.error === null ? undefined : (
          <ActionError error={resolve.error} what="Resolving the problem" />
        )
      }
    />
  );
}

/**
 * What the agents said is broken (a credential, a missing file, a tool failing in silence), open ones only. Nothing
 * when there are none: a person sees this without looking for it, so it never takes room while all is well.
 */
export function Problems({ project }: { project: string | null }) {
  const query = useOpenProblems();
  const problems = (query.data?.problems ?? []).filter(
    (p) => project === null || p.project === project,
  );
  if (problems.length === 0) {
    return null;
  }
  return (
    <Section
      title="Problems"
      count={problems.length}
      description="Reported by the agents on unattended runs. Fix what is broken, then resolve."
    >
      <Card padding="list">
        <List label="Problems">
          {problems.map((problem) => (
            <ProblemRow key={problem.id} problem={problem} showProject={project === null} />
          ))}
        </List>
      </Card>
    </Section>
  );
}
