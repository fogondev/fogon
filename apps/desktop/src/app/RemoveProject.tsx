import { buildPath, keys } from "@fogon/fogond-client";
import { Button, Dialog, DialogContent, DialogFooter, Notice } from "@fogon/ui";
import { useMutation, useQueryClient } from "@tanstack/react-query";
import { useLocation, useNavigate } from "react-router";
import { useFogond } from "./connection.tsx";
import { SyncFlow } from "./ProjectSync.tsx";
import { ErrorText } from "./projects.tsx";

/**
 * "Remove project" (S6): explains what it does, takes the folder out of the list, then shows the sync plan that
 * archives the project in Multica. The folder and its `.fogon/` are never touched.
 */
export function RemoveProjectDialog({ name, onClose }: { name: string; onClose: () => void }) {
  const client = useFogond();
  const queryClient = useQueryClient();
  const navigate = useNavigate();
  const { pathname } = useLocation();
  const remove = useMutation({
    mutationFn: () =>
      client.delete<{ name: string; sync_needed: true }>(buildPath(["projects", name])),
    onSuccess: () => {
      void queryClient.invalidateQueries({ queryKey: keys.projects() });
      // The chat of the project that just left is not there any more.
      if (pathname === `/chat/${name}`) {
        void navigate("/chat", { replace: true });
      }
    },
  });
  return (
    <Dialog open onOpenChange={(open) => (open ? undefined : onClose())}>
      <DialogContent
        confirm={!remove.isSuccess}
        title={remove.isSuccess ? `${name} was removed` : `Remove ${name}?`}
        description={
          remove.isSuccess
            ? "It is archived in Multica when you apply this sync."
            : "It is archived in Multica at the next sync. The folder is not touched: its .fogon/ stays where it is."
        }
      >
        {remove.isSuccess ? (
          <SyncFlow onClose={onClose} />
        ) : (
          <>
            {remove.isError ? (
              <Notice title="Fogón could not remove the project">
                <ErrorText error={remove.error} />
              </Notice>
            ) : null}
            <DialogFooter>
              <Button autoFocus onClick={onClose}>
                Cancel
              </Button>
              <Button
                variant="destructive"
                disabled={remove.isPending}
                onClick={() => remove.mutate()}
              >
                Remove project
              </Button>
            </DialogFooter>
          </>
        )}
      </DialogContent>
    </Dialog>
  );
}
