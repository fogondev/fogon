import { buildPath, type components, type FogondError, keys } from "@fogon/fogond-client";
import { useMutation, useQuery } from "@tanstack/react-query";
import { useFogond } from "../../app/connection.tsx";

type Schemas = components["schemas"];

/** What `GET /v1/setup/orchestrator` answers. */
export interface OrchestratorInfo {
  url: string | null;
  workspace: string | null;
  token_stored: boolean;
}

/** The stove: provider CLIs and `gh`. Re-read when the window regains focus. */
export function useSetupCheck() {
  const client = useFogond();
  return useQuery({
    queryKey: keys.setup("check"),
    queryFn: ({ signal }) =>
      client.get<Schemas["SetupCheck"]>(buildPath(["setup", "check"]), { signal }),
    refetchOnWindowFocus: true,
  });
}

/** The orchestrator's URL, workspace and whether a token is stored (never the token). */
export function useSetupOrchestrator() {
  const client = useFogond();
  return useQuery({
    queryKey: keys.setup("orchestrator"),
    queryFn: ({ signal }) =>
      client.get<OrchestratorInfo>(buildPath(["setup", "orchestrator"]), { signal }),
    refetchOnWindowFocus: true,
  });
}

/** The kitchen summary; never requested in setup mode (it would be a `409`). */
export function useKitchen() {
  const client = useFogond();
  return useQuery({
    queryKey: keys.kitchen(),
    queryFn: ({ signal }) => client.get<Schemas["Kitchen"]>(buildPath(["kitchen"]), { signal }),
    staleTime: Number.POSITIVE_INFINITY,
  });
}

/** The doctor: a mutation, so it only runs when the human presses the button. It never retries. */
export function useRunDoctor() {
  const client = useFogond();
  return useMutation<Schemas["DoctorReport"], FogondError>({
    mutationKey: keys.doctor(),
    mutationFn: () => client.get<Schemas["DoctorReport"]>(buildPath(["doctor"])),
    retry: 0,
  });
}
