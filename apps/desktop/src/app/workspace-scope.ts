import { buildPath, keys } from "@fogon/fogond-client";
import { useQuery } from "@tanstack/react-query";
import { useSyncExternalStore } from "react";
import { useConnectionState, useFogond } from "./connection.tsx";

/** The workspace every orchestrator has, and the one a fresh install is in (D140). */
export const DEFAULT_WORKSPACE = "default";

/** The localStorage key of the workspace the human works in. */
const STORAGE_KEY = "fogon.workspace";

// The choice is a UI preference, kept like the sidebar's width. Storage can be missing or refuse a write: the choice
// then holds for this session only.
let session: string | null = null;
const listeners = new Set<() => void>();

function stored(): string {
  if (session !== null) {
    return session;
  }
  try {
    return window.localStorage.getItem(STORAGE_KEY) ?? DEFAULT_WORKSPACE;
  } catch {
    return DEFAULT_WORKSPACE;
  }
}

function remember(workspace: string): void {
  session = workspace;
  try {
    window.localStorage.setItem(STORAGE_KEY, workspace);
    session = null;
  } catch {
    // Nothing to do: the session keeps it.
  }
  for (const listener of listeners) {
    listener();
  }
}

function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

/** What the screens need to know of the workspaces. */
export interface WorkspaceScope {
  /** The workspaces, `default` first; just `default` until the daemon answers. */
  names: string[];
  /** The one the human works in: the kept one when it still exists, else `default`. */
  current: string;
  /** What the projects are filtered by: nothing while `default` is the only workspace (the list is as it always was). */
  filter: string | undefined;
  /** The daemon answered, or failed to: the projects can be asked for with the right filter. */
  settled: boolean;
  /** Works in `workspace` from now on (kept for the next start). */
  choose: (workspace: string) => void;
}

/** The workspaces of the orchestrator and the one chosen. Nothing is asked before the health check passes. */
export function useWorkspaceScope(): WorkspaceScope {
  const client = useFogond();
  const connection = useConnectionState();
  const ready = connection.kind === "connected" && !connection.setupMode;
  const list = useQuery({
    queryKey: keys.workspaces(),
    queryFn: async () => {
      const doc = await client.get<{ workspaces: { name: string }[] }>(buildPath(["workspaces"]));
      return (doc.workspaces ?? []).map((workspace) => workspace.name);
    },
    enabled: ready,
    retry: false,
  });
  const chosen = useSyncExternalStore(subscribe, stored);
  const names = list.data !== undefined && list.data.length > 0 ? list.data : [DEFAULT_WORKSPACE];
  const current = names.includes(chosen) ? chosen : DEFAULT_WORKSPACE;
  return {
    names,
    current,
    filter: names.length > 1 ? current : undefined,
    settled: list.isSuccess || list.isError,
    choose: remember,
  };
}
