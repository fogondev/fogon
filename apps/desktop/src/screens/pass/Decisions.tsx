import { buildPath, type components, FogondError, keys } from "@fogon/fogond-client";
import {
  Button,
  Dialog,
  DialogContent,
  DialogFooter,
  FieldError,
  Notice,
  Textarea,
} from "@fogon/ui";
import { useMutation, useQueryClient } from "@tanstack/react-query";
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

/** Merge and Send back: the human's decisions at the pass, each behind a confirmation. */
export function Decisions({ pass }: { pass: Pass }) {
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
  } else if (mergeable.length === 0) {
    mergeNote = "There is no open pull request to merge.";
  }
  const count = mergeable.length;
  const tooLong = comment.length > MAX_COMMENT;

  return (
    <section aria-label="Decisions" className="flex flex-col gap-3">
      <div className="flex flex-wrap items-center gap-2">
        <Button
          variant="primary"
          disabled={mergeNote !== null || merge.isPending}
          onClick={() => setMerging(true)}
        >
          Merge
        </Button>
        <Button disabled={backMissing || back.isPending} onClick={() => setSending(true)}>
          Send back
        </Button>
      </div>
      {mergeNote === null ? null : <p className="text-body-sm text-ink-muted">{mergeNote}</p>}
      {backMissing ? (
        <p className="text-body-sm text-ink-muted">This daemon does not serve sending back yet.</p>
      ) : null}
      {merge.isError && !mergeMissing ? <ActionError error={merge.error} what="The merge" /> : null}
      {back.isError && !backMissing ? <ActionError error={back.error} what="Sending back" /> : null}
      {sentBack === null ? null : (
        <Notice tone="warning" title={`Sent back to ${sentBack.to}`}>
          The issue moved from {sentBack.from}. Your comment is on the issue.
        </Notice>
      )}
      {merged === null ? null : (
        <ul aria-label="Merge results" className="flex flex-col gap-1">
          {merged.prs.map((result) => (
            <li key={result.url} className="flex flex-wrap items-center gap-2 text-body-sm">
              <span className="font-mono">{result.url.replace("https://github.com/", "")}</span>
              <span className="font-medium">{result.result}</span>
              {result.message === null ? null : <SafeText text={result.message} />}
            </li>
          ))}
        </ul>
      )}

      <Dialog open={merging} onOpenChange={setMerging}>
        <DialogContent
          confirm
          title="Merge this issue?"
          description="Each pull request is merged at exactly the head shown here, with your GitHub identity. This cannot be undone."
        >
          <ul className="flex flex-col gap-1 font-mono text-label">
            {mergeable.map((p) => (
              <li key={p.url}>
                {`${p.repo} #${p.number} at ${(p.head_sha ?? "").slice(0, 7)}`}
                {p.since_checks ? (
                  <span className="block font-sans text-ink-muted">
                    {sinceLine(p.since_checks)}
                  </span>
                ) : null}
              </li>
            ))}
          </ul>
          <DialogFooter>
            <Button autoFocus onClick={() => setMerging(false)}>
              Cancel
            </Button>
            <Button variant="destructive" disabled={merge.isPending} onClick={() => merge.mutate()}>
              {`Merge ${count} pull request${count === 1 ? "" : "s"}`}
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
          <label htmlFor="send-back-comment" className="text-label text-ink-muted">
            Comment
          </label>
          <Textarea
            id="send-back-comment"
            aria-label="Comment"
            aria-invalid={tooLong}
            value={comment}
            onChange={(event) => setComment(event.target.value)}
          />
          {tooLong ? (
            <FieldError>The comment is at most {MAX_COMMENT} characters.</FieldError>
          ) : null}
          <DialogFooter>
            <Button autoFocus onClick={() => setSending(false)}>
              Cancel
            </Button>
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
