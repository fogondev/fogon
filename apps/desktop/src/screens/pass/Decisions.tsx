import { buildPath, type components, FogondError, keys } from "@fogon/fogond-client";
import {
  Button,
  Card,
  Dialog,
  DialogContent,
  DialogFooter,
  FieldError,
  FieldHint,
  InlineWarning,
  issueStatusLabel,
  mergeLabel,
  pullRequests,
  StatusBadge,
  Textarea,
} from "@fogon/ui";
import { useMutation, useQueryClient } from "@tanstack/react-query";
import { CircleCheck } from "lucide-react";
import { useRef, useState } from "react";
import { useFogond } from "../../app/connection.tsx";
import { SafeText } from "../chat/SafeText.tsx";
import { ActionError } from "./errors.tsx";
import { sinceLine } from "./since.tsx";

type Pass = components["schemas"]["Pass"];
type MergeResult = components["schemas"]["MergeResult"];
type SendBackResult = { issue: string; from: string; to: string };

/** The status the human decides at (D91: after QA's `qa_review` gate). */
const READY = "ready_for_human";
const MAX_COMMENT = 4000;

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

/** A decision that went through, in words, with a check. */
function Outcome({ children }: { children: string }) {
  return (
    <p role="status" className="flex items-start gap-2 text-body text-ink-foreground">
      <CircleCheck
        aria-hidden
        size={16}
        strokeWidth={1.75}
        className="mt-0.5 shrink-0 text-status-success"
      />
      {children}
    </p>
  );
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
 * Merge and Send back: the human's decisions at the pass, each behind a confirmation. It is the page's pinned
 * footer (the decision bar): the facts above it scroll; what a decision did shows in it, right above the buttons.
 */
export function Decisions({
  pass,
  layout = "bar",
}: {
  pass: Pass;
  /**
   * `bar`: the page's pinned footer (a narrow window). `card`: "Your call", the decision card at the top of the
   * page's aside (from 1100 px): Merge first and full width, then the way to send it back. Same decisions, same
   * confirmations; only the layout changes.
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
  const [sending, setSending] = useState(false);
  const [comment, setComment] = useState("");
  const [merged, setMerged] = useState<MergeResult | null>(null);
  const [sentBack, setSentBack] = useState<SendBackResult | null>(null);
  const mergeKey = useIdempotency();
  const backKey = useIdempotency();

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

  const backBody = { expected_status: status, comment: comment.trim() };
  const back = useMutation({
    mutationFn: () =>
      client.post<SendBackResult>(buildPath(["issues", issue, "send-back"]), backBody, {
        idempotencyKey: backKey.keyFor(backBody),
      }),
    onSuccess: (result) => {
      backKey.clear();
      setSentBack(result);
      setComment("");
      refresh();
    },
    onError: (error) => {
      if (error instanceof FogondError && error.code === "conflict") {
        refresh();
      }
    },
    onSettled: () => setSending(false),
  });

  const mergeMissing = notServed(merge.error);
  const backMissing = notServed(back.error);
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
  const changed = mergeable.filter((p) => p.since_checks).length;
  const tooLong = comment.length > MAX_COMMENT;
  const outcomes =
    (merge.isError && !mergeMissing) ||
    (back.isError && !backMissing) ||
    sentBack !== null ||
    merged !== null;

  const outcomeBlock = outcomes ? (
    <div className="flex flex-col gap-3">
      {merge.isError && !mergeMissing ? <ActionError error={merge.error} what="The merge" /> : null}
      {back.isError && !backMissing ? <ActionError error={back.error} what="Sending back" /> : null}
      {sentBack === null ? null : (
        <Outcome>
          {`Sent back to ${issueStatusLabel(sentBack.to)}. Your comment is on the issue.`}
        </Outcome>
      )}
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
      {mergeNote === null && changed > 0 ? (
        <InlineWarning size="sm">
          {count === 1
            ? "It changed after the checks"
            : `${changed} of ${count} changed after the checks`}
        </InlineWarning>
      ) : null}
      {backMissing ? (
        <p className="text-body-sm text-ink-muted">This daemon does not serve sending back yet.</p>
      ) : null}
    </>
  );
  const card = layout === "card";
  const sendBack = (
    <Button
      size={card ? "lg" : "default"}
      className={card ? "w-full" : undefined}
      disabled={backMissing || back.isPending}
      onClick={() => setSending(true)}
    >
      Send back
    </Button>
  );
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
          <div className="flex flex-col gap-3 border-t border-line-divider pt-4">
            <p className="text-body-sm text-ink-muted">
              Or send it back to the agent, with a comment saying what to change.
            </p>
            {sendBack}
          </div>
        </Card>
      ) : (
        <>
          {outcomeBlock}
          <div className="flex flex-wrap items-center gap-x-4 gap-y-3">
            <div className="flex min-w-[min(100%,16rem)] flex-1 flex-col gap-0.5 text-body">
              {noteBlock}
            </div>
            <div className="flex shrink-0 items-center gap-2">
              {sendBack}
              {mergeButton}
            </div>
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
                {p.since_checks ? (
                  <InlineWarning size="sm">{sinceLine(p.since_checks)}</InlineWarning>
                ) : null}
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

      <Dialog open={sending} onOpenChange={setSending}>
        <DialogContent
          confirm
          title="Send this issue back?"
          description="Your comment goes to the issue and it returns to the previous step of the workflow."
        >
          <label htmlFor="send-back-comment" className="text-body-sm text-ink-muted">
            Comment
          </label>
          <Textarea
            id="send-back-comment"
            aria-label="Comment"
            aria-invalid={tooLong}
            aria-describedby="send-back-comment-note"
            rows={3}
            value={comment}
            onChange={(event) => setComment(event.target.value)}
          />
          {tooLong ? (
            <FieldError id="send-back-comment-note">
              The comment is at most {MAX_COMMENT} characters.
            </FieldError>
          ) : (
            <FieldHint id="send-back-comment-note">
              Required: say what to change. It goes to the issue.
            </FieldHint>
          )}
          <DialogFooter>
            <Button onClick={() => setSending(false)}>Cancel</Button>
            <Button
              variant="destructive"
              disabled={back.isPending || comment.trim() === "" || tooLong}
              onClick={() => back.mutate()}
            >
              Send it back
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </section>
  );
}
