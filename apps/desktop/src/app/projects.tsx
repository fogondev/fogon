import {
  buildPath,
  type components,
  type FogondClient,
  FogondError,
  keys,
} from "@fogon/fogond-client";
import { useQuery } from "@tanstack/react-query";
import { SafeText } from "../screens/chat/SafeText.tsx";
import { useConnectionState, useFogond } from "./connection.tsx";
import { useWorkspaceScope } from "./workspace-scope.ts";

/** One project of `GET /v1/projects`. */
export type ProjectEntry = components["schemas"]["ProjectEntry"];

/** The projects of the daemon, of one workspace when it is named (D140). */
export async function fetchProjects(client: FogondClient, workspace?: string) {
  const doc = await client.get<{ projects: ProjectEntry[]; warnings: string[] }>(
    buildPath(["projects"], { workspace }),
  );
  return { projects: doc.projects ?? [], warnings: doc.warnings ?? [] };
}

/**
 * The projects of the workspace the human is in; nothing is asked before the health check passes, or in setup mode,
 * nor before the workspaces are known (the list would flash the other workspaces' projects).
 */
export function useProjects() {
  const client = useFogond();
  const connection = useConnectionState();
  const scope = useWorkspaceScope();
  const ready = connection.kind === "connected" && !connection.setupMode;
  return useQuery({
    queryKey: keys.projects(scope.filter),
    queryFn: () => fetchProjects(client, scope.filter),
    enabled: ready && scope.settled,
  });
}

/** The code of a failed request. */
export function errorCode(error: unknown): string {
  return error instanceof FogondError ? error.code : "unknown";
}

/** Whether the orchestrator refused the action for this user's role (`403 forbidden`), as opposed to being down. */
export function isForbidden(error: unknown): boolean {
  return errorCode(error) === "forbidden";
}

/** The daemon's message of a failed request with its code: untrusted text, rendered as text only. */
export function ErrorText({ error }: { error: unknown }) {
  if (isForbidden(error)) {
    return (
      <span>Your role on the orchestrator does not allow this. Ask an admin to do it for you.</span>
    );
  }
  const detail = error instanceof FogondError ? error.detail : undefined;
  return (
    <>
      {detail === undefined ? null : <SafeText text={detail} />} <span>({errorCode(error)})</span>
    </>
  );
}

/** A project name for a folder: lowercase letters, digits and dashes, starting with a letter (`fogon-core`'s `Name`). */
export function suggestName(path: string): string {
  const base = path.split(/[\\/]/).filter(Boolean).at(-1) ?? "";
  const slug = base
    .toLowerCase()
    .replaceAll(/[^a-z0-9]+/g, "-")
    .replaceAll(/^-+|-+$/g, "")
    .slice(0, 63)
    .replaceAll(/-+$/g, "");
  return /^[a-z]/.test(slug) ? slug : slug === "" ? "" : `p-${slug}`.slice(0, 63);
}
