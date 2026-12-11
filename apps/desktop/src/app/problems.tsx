import { buildPath, type components, keys } from "@fogon/fogond-client";
import { useQuery } from "@tanstack/react-query";
import { useConnectionState, useFogond } from "./connection.tsx";

export type Problem = components["schemas"]["Problem"];

/**
 * The open problems the agents reported (`report_problem`): the sidebar's badge and the Service screen's list read
 * the same query, which the event stream refreshes (`problem.*`).
 */
export function useOpenProblems() {
  const client = useFogond();
  const connection = useConnectionState();
  const ready = connection.kind === "connected" && !connection.setupMode;
  return useQuery({
    queryKey: keys.problems(),
    queryFn: () =>
      client.get<{ open: number; problems: Problem[] }>(
        buildPath(["problems"], { status: "open" }),
      ),
    enabled: ready,
  });
}
