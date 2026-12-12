import { buildPath, type components, type FogondClient, keys } from "@fogon/fogond-client";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useConnectionState, useFogond } from "../../app/connection.tsx";
import { useWorkspaceScope } from "../../app/workspace-scope.ts";

export type Secret = components["schemas"]["Secret"];
export type SecretList = components["schemas"]["SecretList"];
export type SecretRuntime = components["schemas"]["SecretRuntime"];

/**
 * Fogón's rule for a secret's name (`SecretName` in the core): 1 to 64 letters, digits or `_`, not starting with a
 * digit, and never `FOGON_*`, which is reserved.
 */
const SECRET_NAME = /^[A-Za-z_][A-Za-z0-9_]{0,63}$/;

/** Whether `value` is a name the daemon accepts for a secret. */
export function isSecretName(value: string): boolean {
  return SECRET_NAME.test(value) && !value.toUpperCase().startsWith("FOGON_");
}

/** The path of the secrets of `workspace`, or of one of them. */
export function secretsPath(
  workspace: string | undefined,
  secret?: Pick<Secret, "scope" | "name">,
): string {
  return buildPath(secret === undefined ? ["secrets"] : ["secrets", secret.scope, secret.name], {
    workspace,
  });
}

/** The secrets of one workspace and its runtimes (`listSecrets`). */
export function fetchSecrets(
  client: FogondClient,
  workspace: string | undefined,
): Promise<SecretList> {
  return client.get<SecretList>(secretsPath(workspace));
}

/**
 * The secrets of the workspace the human is in. The sidebar's badge and the screen read the same query, so a write
 * refreshes both; a failed read (local mode answers `501`) is not retried.
 */
export function useSecrets() {
  const client = useFogond();
  const connection = useConnectionState();
  const scope = useWorkspaceScope();
  const ready = connection.kind === "connected" && !connection.setupMode && scope.settled;
  return {
    workspace: scope.current,
    /** The workspace to name in a request: none while `default` is the only one, as the projects are asked for. */
    filter: scope.filter,
    query: useQuery({
      queryKey: keys.secrets(scope.current),
      queryFn: () => fetchSecrets(client, scope.filter),
      enabled: ready,
      retry: false,
    }),
  };
}

/** Refreshes every list of secrets. */
export function useRefreshSecrets(): () => Promise<void> {
  const queryClient = useQueryClient();
  return async () => {
    await queryClient.invalidateQueries({ queryKey: keys.secrets() });
  };
}

/** How many secrets wait for at least one runtime (the sidebar's badge). */
export function pendingCount(secrets: readonly Secret[]): number {
  return secrets.filter((secret) => secret.pending.length > 0).length;
}

/** "agent reviewer" or "project demo": what a secret belongs to, in words. */
export function scopeLabel(secret: Pick<Secret, "kind" | "owner">): string {
  return `${secret.kind} ${secret.owner}`;
}

/** "Pending for beta" or "Pending for beta, vps": the runtimes that cannot open the secret yet. */
export function pendingLabel(pending: readonly string[]): string {
  return `Pending for ${pending.join(", ")}`;
}
