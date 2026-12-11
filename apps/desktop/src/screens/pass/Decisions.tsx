import { buildPath, type components, FogondError, keys } from "@fogon/fogond-client";
import {
  Button,
  Card,
  Dialog,
  DialogContent,
  DialogFooter,
  mergeLabel,
  pullRequests,
  StatusBadge,
} from "@fogon/ui";
import { useMutation, useQueryClient } from "@tanstack/react-query";
import { useRef, useState } from "react";
import { useFogond } from "../../app/connection.tsx";
import { SafeText } from "../chat/SafeText.tsx";
import { ActionError } from "./errors.tsx";

type Pass = components["schemas"]["Pass"];
type MergeResult = components["schemas"]["MergeResult"];

/** The status the human decides at (D91: after QA's `qa_review` gate). */
const READY = "ready_for_human";

const notServed = (error: unknown) => error instanceof FogondError && error.status === 404;

/** One Idempotency-Key per user action: a retry of the same body reuses it. */
function useIdempotency() {
  const pending = useRef<{ body: string; key: string } | null>(null);
  return {
    keyFor(body: unknown): string {
      const serialized = JSON.stringify(body);
      if (pending.current?.body !== serialized) {
        pending.current = { body: serialized, key: crypto.randomUUID() };
      }
      return pending.current.key;
    },
    clear() {
      pending.current = null;
    },
  };
}

/** `fogondev/fogon #7` from a pull request's GitHub address; the address itself when it is not one. */
function shortPull(url: string): string {
  const match = /^https:\/\/github\.com\/([^/]+\/[^/]+)\/pull\/(\d+)$/.exec(url);
  return match === null ? url : `${match[1]} #${match[2]}`;
}

/** What happened to each pull request of a merge: merged, already merged, or why not. */
function MergeResults({ result }: { result: MergeResult }) {
  return (
    <ul aria-label="Merge results" className="flex flex-col gap-1.5">
      {result.prs.map((pr) => {
        const label = mergeLabel(pr.result);
        return (
          <li key={pr.url} className="flex flex-wrap items-center gap-x-2 gap-y-1 text-body">
            <StatusBadge size="sm" status={label.status} label={label.label} />
            <span className="text-ink-foreground tabular-nums">{shortPull(pr.url)}</span>
            {pr.message === null ? null : (
              <span className="text-ink-muted">
                <SafeText text={pr.message} />
              </span>
            )}
          </li>
        );
      })}
    </ul>
  );
}

/**
 * Merge: the human's decision at the pass, behind a confirmation. It is the page's pinned
 * footer (the decision bar): the facts above it scroll; what a decision did shows in it, right above the buttons.
 */
export function Decisions({
  pass,
  layout = "bar",
}: {
  pass: Pass;
  /**
   * `bar`: the page's pinned footer (a narrow window). `card`: "Your call", the decision card at the top of the
   * page's aside (from 1100 px): Merge, full width. Same decision, same
   * confirmation; only the layout changes.
   */
  layout?: "bar" | "card";
}) {
  const client = useFogond();
  const queryClient = useQueryClient();
  const issue = pass.issue.key;
  const status = pass.issue.status;
  const refresh = () => {
    void queryClient.invalidateQueries({ queryKey: keys.pass(issue) });
    void queryClient.invalidateQueries({ queryKey: ["fogond", "service"] });
  };

  const mergeable =
    pass.github === "available"
      ? pass.prs.filter((p) => p.state === "open" && p.head_sha !== null)
      : [];
  const [merging, setMerging] = useState(false);
  const [merged, setMerged] = useState<MergeResult | null>(null);
  const mergeKey = useIdempotency();

  const mergeBody = {
    expected_status: status,
    prs: mergeable.map((p) => ({ url: p.url, head_sha: p.head_sha as string })),
  };
  const merge = useMutation({
    mutationFn: () =>
      client.post<MergeResult>(buildPath(["issues", issue, "merge"]), mergeBody, {
        idempotencyKey: mergeKey.keyFor(mergeBody),
      }),
    onSuccess: (result) => {
      mergeKey.clear();
      setMerged(result);
      refresh();
    },
    onError: (error) => {
      if (error instanceof FogondError && error.code === "conflict") {
        refresh();
      }
    },
    onSettled: () => setMerging(false),
  });

  const mergeMissing = notServed(merge.error);
  let mergeNote: string | null = null;
  if (mergeMissing) {
    mergeNote = "This daemon does not serve merging yet.";
  } else if (status !== READY) {
    mergeNote = "Merging is only offered for an issue that is ready for you.";
  } else if (pass.github !== "available") {
    mergeNote = "Merging waits for GitHub: the pull requests cannot be read right now.";
  } else if (mergeable.length === 0) {
    mergeNote = "There is no open pull request to merge.";
  }
  const count = mergeable.length;
  const outcomes = (merge.isError && !mergeMissing) || merged !== null;

  const outcomeBlock = outcomes ? (
    <div className="flex flex-col gap-3">
      {merge.isError && !mergeMissing ? <ActionError error={merge.error} what="The merge" /> : null}
      {merged === null ? null : <MergeResults result={merged} />}
    </div>
  ) : null;
  const noteBlock = (
    <>
      {mergeNote === null ? (
        <p className="text-ink-foreground">
          {`Merges ${pullRequests(count)} at the heads shown, with your GitHub identity.`}
        </p>
      ) : (
        <p className="text-ink-muted">{mergeNote}</p>
      )}
    </>
  );
  const card = layout === "card";
  const mergeButton = (
    <Button
      variant="primary"
      size={card ? "xl" : "default"}
      className={card ? "w-full" : undefined}
      disabled={mergeNote !== null || merge.isPending}
      onClick={() => setMerging(true)}
    >
      Merge
    </Button>
  );
  return (
    <section aria-label="Decision" className="flex flex-col gap-3">
      {card ? (
        <Card variant="panel" className="flex flex-col gap-4 p-5">
          {outcomeBlock}
          <div className="flex flex-col gap-1 text-body">{noteBlock}</div>
          {mergeButton}
        </Card>
      ) : (
        <>
          {outcomeBlock}
          <div className="flex flex-wrap items-center gap-x-4 gap-y-3">
            <div className="flex min-w-[min(100%,16rem)] flex-1 flex-col gap-0.5 text-body">
              {noteBlock}
            </div>
            <div className="flex shrink-0 items-center gap-2">{mergeButton}</div>
          </div>
        </>
      )}
      <Dialog open={merging} onOpenChange={setMerging}>
        <DialogContent
          confirm
          title="Merge this issue?"
          description="Each pull request is merged at exactly the head shown here, with your GitHub identity. This cannot be undone."
        >
          <ul className="flex flex-col gap-2 text-body">
            {mergeable.map((p) => (
              <li key={p.url} className="flex flex-col gap-0.5">
                <span className="text-ink-foreground tabular-nums">
                  {`${p.repo} #${p.number} at `}
                  <span className="font-mono">{(p.head_sha ?? "").slice(0, 7)}</span>
                </span>
              </li>
            ))}
          </ul>
          <DialogFooter>
            <Button onClick={() => setMerging(false)}>Cancel</Button>
            <Button variant="destructive" disabled={merge.isPending} onClick={() => merge.mutate()}>
              {`Merge ${pullRequests(count)}`}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </section>
  );
}
