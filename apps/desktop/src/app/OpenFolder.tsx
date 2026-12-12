import { buildPath, type components, FogondError, isName, keys } from "@fogon/fogond-client";
import {
  Button,
  type ButtonProps,
  Dialog,
  DialogContent,
  DialogFooter,
  FieldError,
  IconButton,
  Input,
  Notice,
  Skeleton,
  Tooltip,
  type TooltipProps,
} from "@fogon/ui";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useState } from "react";
import { useNavigate } from "react-router";
import { SafeText } from "../screens/chat/SafeText.tsx";
import { useFogond } from "./connection.tsx";
import { pickFolder } from "./folder-picker.ts";
import { SyncFlow } from "./ProjectSync.tsx";
import { ErrorText, errorCode, suggestName } from "./projects.tsx";

type Inspection = components["schemas"]["FolderInspection"];
type Opened = { name: string; path: string; created: string[]; sync_needed: boolean };

/** What the human sees about the folder and decides: load it, or name it so Fogón creates `.fogon/`. */
function OpenFolderDialog({ path, onClose }: { path: string; onClose: () => void }) {
  const client = useFogond();
  const queryClient = useQueryClient();
  const navigate = useNavigate();
  const [name, setName] = useState(() => suggestName(path));
  const [needName, setNeedName] = useState(false);
  const inspection = useQuery({
    queryKey: keys.setup("inspect", path),
    queryFn: () => client.post<Inspection>(buildPath(["setup", "projects", "inspect"]), { path }),
    gcTime: 0,
    staleTime: 0,
    retry: false,
  });
  const bring = useMutation({
    mutationFn: (body: { path: string; name?: string }) =>
      client.post<Opened>(buildPath(["setup", "projects"]), body),
    onSuccess: () => {
      void queryClient.invalidateQueries({ queryKey: keys.projects() });
    },
    onError: (error) => {
      // A `.fogon/` without a project file has no name to load: ask for one and try again.
      if (error instanceof FogondError && error.code === "invalid_name") {
        setNeedName(true);
      }
    },
  });

  const found = inspection.data?.fogon.present === true;
  const projectName = inspection.data?.fogon.project_name ?? null;
  // A `.fogon/` without a valid project file has no name to load: ask for one up front.
  const askName = inspection.isSuccess && (!found || projectName === null || needName);
  const nameValid = isName(name);
  const openChat = (project: string) => {
    onClose();
    void navigate(`/chat/${project}`);
  };

  let body: React.ReactNode;
  if (bring.isSuccess) {
    const opened = bring.data;
    body = opened.sync_needed ? (
      <div className="flex flex-col gap-3">
        <p role="status">
          <strong>{opened.name} is open.</strong> It has no chat until the orchestrator has it: here
          is what the sync would do.
        </p>
        <SyncFlow
          onClose={onClose}
          done={
            <Button variant="primary" onClick={() => openChat(opened.name)}>
              Open chat
            </Button>
          }
        />
      </div>
    ) : (
      <>
        <p role="status">
          <strong>{opened.name} is open</strong>
        </p>
        <DialogFooter>
          <Button variant="primary" onClick={() => openChat(opened.name)}>
            Open chat
          </Button>
        </DialogFooter>
      </>
    );
  } else if (inspection.isPending) {
    body = <Skeleton className="h-16" aria-busy />;
  } else if (inspection.isError) {
    body = (
      <>
        <Notice title="Fogón could not look at that folder">
          <ErrorText error={inspection.error} />
        </Notice>
        <DialogFooter>
          <Button onClick={onClose}>Close</Button>
        </DialogFooter>
      </>
    );
  } else {
    body = (
      <form
        className="flex flex-col gap-3"
        onSubmit={(event) => {
          event.preventDefault();
          if (askName && !nameValid) {
            return;
          }
          bring.mutate(askName ? { path, name } : { path });
        }}
      >
        <p className="text-body">
          {found && projectName !== null ? (
            <>
              Found .fogon/ here: Fogón loads the project <SafeText text={projectName} /> from it.
            </>
          ) : found ? (
            <>Found .fogon/ here, with no project file: name the project.</>
          ) : (
            <>There is no .fogon/ here: Fogón will create it.</>
          )}
        </p>
        {inspection.data.home_repo === null ? null : (
          <p className="text-body text-ink-muted">
            Origin: <SafeText text={inspection.data.home_repo} />
          </p>
        )}
        {askName ? (
          <div>
            <label htmlFor="project-name" className="text-body-sm text-ink-muted">
              Project name
            </label>
            <Input
              id="project-name"
              value={name}
              onChange={(event) => setName(event.target.value)}
              aria-invalid={!nameValid}
              aria-describedby={nameValid ? undefined : "project-name-error"}
            />
            {nameValid ? null : (
              <FieldError id="project-name-error">
                Use lowercase letters, digits and dashes, starting with a letter.
              </FieldError>
            )}
          </div>
        ) : null}
        {bring.isError ? (
          <Notice title="Fogón could not open the folder">
            <ErrorText error={bring.error} />
          </Notice>
        ) : null}
        <DialogFooter>
          <Button type="button" onClick={onClose}>
            Cancel
          </Button>
          <Button
            type="submit"
            variant="primary"
            disabled={bring.isPending || (askName && !nameValid)}
          >
            Open project
          </Button>
        </DialogFooter>
      </form>
    );
  }

  return (
    <Dialog open onOpenChange={(open) => (open ? undefined : onClose())}>
      <DialogContent title="Open folder" description={<SafeText text={path} />}>
        {body}
      </DialogContent>
    </Dialog>
  );
}

/** "Open folder…": the native picker, then the dialog that shows what was found and opens the project. */
export function OpenFolderButton({
  children = "Open folder…",
  variant,
  size,
  icon,
  className,
}: Pick<ButtonProps, "variant" | "size" | "className"> & {
  children?: React.ReactNode;
  /** Show only this icon, with `label` as the accessible name and the tooltip (on `side`, top by default). */
  icon?: { node: React.ReactNode; label: string; side?: TooltipProps["side"] };
}) {
  const [path, setPath] = useState<string | null>(null);
  const [failed, setFailed] = useState<unknown>(null);
  const [attempt, setAttempt] = useState(0);
  const choose = async () => {
    setFailed(null);
    try {
      const picked = await pickFolder();
      if (picked !== null) {
        setAttempt((n) => n + 1);
        setPath(picked);
      }
    } catch (error) {
      setFailed(error);
    }
  };
  return (
    <>
      {icon === undefined ? (
        <Button variant={variant} size={size} className={className} onClick={() => void choose()}>
          {children}
        </Button>
      ) : (
        <Tooltip content={icon.label} side={icon.side}>
          <IconButton
            label={icon.label}
            title={undefined}
            variant={variant}
            size={size}
            onClick={() => void choose()}
          >
            {icon.node}
          </IconButton>
        </Tooltip>
      )}
      {failed === null ? null : (
        <p role="alert" className="text-body-sm text-status-failed">
          The folder picker failed ({errorCode(failed)}).
        </p>
      )}
      {path === null ? null : (
        <OpenFolderDialog key={`${attempt}:${path}`} path={path} onClose={() => setPath(null)} />
      )}
    </>
  );
}
