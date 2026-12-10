import { buildPath, type components, FogondError, keys } from "@fogon/fogond-client";
import { useQuery } from "@tanstack/react-query";
import { SafeText } from "../screens/chat/SafeText.tsx";
import { useConnectionState, useFogond } from "./connection.tsx";

/** One project of `GET /v1/projects`. */
export type ProjectEntry = components["schemas"]["ProjectEntry"];

/** The projects of this machine; nothing is asked before the health check passes, or in setup mode. */
export function useProjects() {
  const client = useFogond();
  const connection = useConnectionState();
  const ready = connection.kind === "connected" && !connection.setupMode;
  return useQuery({
    queryKey: keys.projects(),
    queryFn: async () => {
      const doc = await client.get<{ projects: ProjectEntry[]; warnings: string[] }>(
        buildPath(["projects"]),
      );
      return { projects: doc.projects ?? [], warnings: doc.warnings ?? [] };
    },
    enabled: ready,
  });
}

/** The code of a failed request. */
export function errorCode(error: unknown): string {
  return error instanceof FogondError ? error.code : "unknown";
}

/** The daemon's message of a failed request with its code: untrusted text, rendered as text only. */
export function ErrorText({ error }: { error: unknown }) {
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
