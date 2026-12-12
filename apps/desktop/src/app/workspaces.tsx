import { keys } from "@fogon/fogond-client";
import { Select } from "@fogon/ui";
import { useQueryClient } from "@tanstack/react-query";
import { useCallback } from "react";
import { useLocation, useNavigate } from "react-router";
import { useFogond } from "./connection.tsx";
import { fetchProjects } from "./projects.tsx";
import { useWorkspaceScope } from "./workspace-scope.ts";

/**
 * The selector at the top of the sidebar: only when there is more than one workspace, so a machine that has just
 * `default` looks as it always did. Switching opens the new workspace's first project, or the empty state; on the
 * agents screen it stays where it is.
 */
export function WorkspaceSelect() {
  const scope = useWorkspaceScope();
  const client = useFogond();
  const queryClient = useQueryClient();
  const navigate = useNavigate();
  const { pathname } = useLocation();
  const { choose } = scope;
  const onChange = useCallback(
    async (workspace: string) => {
      choose(workspace);
      // The agents screen is about the workspace itself: it stays, on its list (the open agent may not exist there).
      if (pathname === "/agents" || pathname.startsWith("/agents/")) {
        void navigate("/agents");
        return;
      }
      const found = await queryClient
        .fetchQuery({
          queryKey: keys.projects(workspace),
          queryFn: () => fetchProjects(client, workspace),
        })
        .catch(() => null);
      const first = found?.projects[0];
      void navigate(first === undefined ? "/chat" : `/chat/${encodeURIComponent(first.name)}`);
    },
    [choose, client, queryClient, navigate, pathname],
  );
  if (scope.names.length < 2) {
    return null;
  }
  return (
    <div className="shrink-0 px-2.5 pt-2">
      <Select
        label="Workspace"
        value={scope.current}
        onValueChange={(next) => void onChange(next)}
        options={scope.names.map((name) => ({ value: name, label: name }))}
        className="w-full"
      />
    </div>
  );
}
