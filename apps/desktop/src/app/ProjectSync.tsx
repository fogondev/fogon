import { buildPath, type components, FogondError, keys } from "@fogon/fogond-client";
import { Button, Dialog, DialogContent, DialogFooter, Notice, Skeleton } from "@fogon/ui";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { type ReactNode, useState } from "react";
import { SafeText } from "../screens/chat/SafeText.tsx";
import { useFogond } from "./connection.tsx";
import { ErrorText } from "./projects.tsx";

type SyncPlan = components["schemas"]["SyncPlan"];
type ApplyResult = {
  applied: components["schemas"]["SyncChange"][];
  failed: { message: string }[];
};

function plural(count: number, one: string, many: string): string {
  return `${count} ${count === 1 ? one : many}`;
}

/** The plan `error.details.plan` of a `409 conflict`, when the daemon sent one. */
function planOf(error: unknown): SyncPlan | null {
  if (!(error instanceof FogondError) || error.status !== 409) {
    return null;
  }
  const plan = (error.details as { plan?: SyncPlan } | undefined)?.plan;
  return plan !== undefined && typeof plan.fingerprint === "string" ? plan : null;
}

/**
 * What `fogon sync` would change in Multica (D95): the plan, the human's confirmation and the apply. A plan that
 * deletes or archives needs a second, explicit confirmation. `done` is what to offer once the sync is over
 * (a close button by default).
 */
export function SyncFlow({ onClose, done }: { onClose: () => void; done?: ReactNode }) {
  const client = useFogond();
  const queryClient = useQueryClient();
  const [moved, setMoved] = useState(false);
  const [confirmingDeletes, setConfirmingDeletes] = useState(false);
  const plan = useQuery({
    queryKey: keys.syncPlan(),
    queryFn: () => client.get<SyncPlan>(buildPath(["sync", "plan"])),
    // A plan is read when the human looks at it, never reused from before.
    refetchOnMount: "always",
    retry: false,
  });
  const apply = useMutation({
    mutationFn: (current: { fingerprint: string; confirmDeletes: boolean }) =>
      client.post<ApplyResult>(
        buildPath(["sync"]),
        current.confirmDeletes
          ? { fingerprint: current.fingerprint, confirm_deletes: true }
          : { fingerprint: current.fingerprint },
      ),
    onSuccess: () => {
      void queryClient.invalidateQueries({ queryKey: keys.projects() });
      void queryClient.invalidateQueries({ queryKey: ["fogond", "chat"] });
    },
    onError: (error) => {
      const current = planOf(error);
      if (current !== null) {
        queryClient.setQueryData(keys.syncPlan(), current);
        setMoved(true);
        setConfirmingDeletes(false);
      }
    },
  });

  if (apply.isSuccess) {
    const { applied, failed } = apply.data;
    return (
      <div className="flex flex-col gap-3">
        {failed.length === 0 ? (
          <p role="status">Synced: {plural(applied.length, "change", "changes")} applied</p>
        ) : (
          <Notice title="The sync stopped at a change that failed">
            <SafeText text={failed[0]?.message ?? ""} />
            <p className="mt-1">
              {plural(applied.length, "change was", "changes were")} applied before it.
            </p>
          </Notice>
        )}
        <DialogFooter>{done ?? <Button onClick={onClose}>Close</Button>}</DialogFooter>
      </div>
    );
  }
  if (plan.isPending) {
    return <Skeleton className="h-24" aria-busy />;
  }
  if (plan.isError) {
    return (
      <Notice
        title="Fogón could not read the sync plan"
        action={
          <Button size="sm" onClick={() => void plan.refetch()}>
            Try again
          </Button>
        }
      >
        <ErrorText error={plan.error} />
      </Notice>
    );
  }

  const current = plan.data;
  const deletes = current.changes.filter((change) => change.action === "delete");
  const blocked = current.blockers.length > 0;
  const applyNow = (confirmDeletes: boolean) =>
    apply.mutate({ fingerprint: current.fingerprint, confirmDeletes });
  return (
    <div className="flex flex-col gap-3">
      {moved ? (
        <Notice tone="warning" title="The plan changed">
          Multica or the project list changed while you were looking at it. Nothing was applied;
          review the new plan.
        </Notice>
      ) : null}
      {current.blockers.length > 0 ? (
        <Notice title="This plan cannot be applied">
          <ul className="list-disc pl-4">
            {current.blockers.map((blocker) => (
              <li key={blocker}>
                <SafeText text={blocker} />
              </li>
            ))}
          </ul>
        </Notice>
      ) : null}
      {current.warnings.length > 0 ? (
        <Notice tone="warning" title="Worth a look">
          <ul className="list-disc pl-4">
            {current.warnings.map((warning) => (
              <li key={warning}>
                <SafeText text={warning} />
              </li>
            ))}
          </ul>
        </Notice>
      ) : null}
      {current.empty ? (
        <p className="text-ink-muted">Multica is up to date: there is nothing to sync.</p>
      ) : (
        <ul aria-label="Sync plan" className="flex flex-col gap-1 text-body-sm">
          {current.changes.map((change) => (
            <li key={`${change.action}:${change.kind}:${change.target}`}>
              <span className="font-mono text-label text-ink-muted">
                {change.action} {change.kind}
              </span>{" "}
              <SafeText text={change.target} />
              {" — "}
              <span className="text-ink-muted">
                <SafeText text={change.detail} />
              </span>
            </li>
          ))}
        </ul>
      )}
      {apply.isError && planOf(apply.error) === null ? (
        <Notice title="The sync was not applied">
          <ErrorText error={apply.error} />
        </Notice>
      ) : null}
      {confirmingDeletes ? (
        <Notice
          tone="warning"
          title={`This plan deletes or archives ${plural(deletes.length, "thing", "things")} in Multica`}
        >
          <ul className="list-disc pl-4">
            {deletes.map((change) => (
              <li key={`${change.kind}:${change.target}`}>
                {change.kind} <SafeText text={change.target} />
              </li>
            ))}
          </ul>
        </Notice>
      ) : null}
      <DialogFooter>
        <Button onClick={confirmingDeletes ? () => setConfirmingDeletes(false) : onClose}>
          {confirmingDeletes ? "Back" : "Not now"}
        </Button>
        {confirmingDeletes ? (
          <Button variant="primary" disabled={apply.isPending} onClick={() => applyNow(true)}>
            Confirm deletes and apply
          </Button>
        ) : (
          <Button
            variant="primary"
            disabled={blocked || current.empty || apply.isPending}
            onClick={() => (deletes.length > 0 ? setConfirmingDeletes(true) : applyNow(false))}
          >
            Apply
          </Button>
        )}
      </DialogFooter>
    </div>
  );
}

/** The sync plan in its own dialog, for the screens that offer the sync on its own. */
export function SyncDialog({
  open,
  onOpenChange,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
}) {
  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent
        title="Sync with Multica"
        description="What Fogón would change in Multica. Nothing happens until you apply it."
      >
        <SyncFlow onClose={() => onOpenChange(false)} />
      </DialogContent>
    </Dialog>
  );
}
