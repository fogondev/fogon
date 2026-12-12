import type { ReactNode } from "react";
import { Navigate, type RouteObject, useParams } from "react-router";
import { Activity } from "../screens/activity/Activity.tsx";
import { Agents } from "../screens/agents/Agents.tsx";
import { Chat } from "../screens/chat/Chat.tsx";
import { ChatHome } from "../screens/chat/ChatHome.tsx";
import { Pass } from "../screens/pass/Pass.tsx";
import { ProjectSettings } from "../screens/projects/ProjectSettings.tsx";
import { Secrets } from "../screens/secrets/Secrets.tsx";
import { Service } from "../screens/service/Service.tsx";
import { Welcome } from "../screens/welcome/Welcome.tsx";
import { NotFound } from "./NotFound.tsx";
import { isIssueKey, isName } from "./params.ts";
import { RouteError } from "./RouteError.tsx";
import { Shell } from "./Shell.tsx";

/** Renders `children` only when the route parameter is valid (or absent, when `optional`); otherwise not-found. */
function Guard({
  param,
  kind,
  optional = false,
  children,
}: {
  param: string;
  kind: "name" | "issue";
  optional?: boolean;
  children: ReactNode;
}) {
  const value = useParams()[param];
  const valid =
    (optional && value === undefined) || (kind === "name" ? isName(value) : isIssueKey(value));
  return valid ? children : <NotFound />;
}

const galleryRoute = {
  lazy: async () => ({ Component: (await import("../screens/gallery/Gallery.tsx")).Gallery }),
} satisfies RouteObject;

/**
 * The route table (spec, "Routing and the shell"). The gallery routes are only built when `gallery` is true, so a
 * release build without the flag does not contain them.
 */
export function appRoutes({ gallery }: { gallery: boolean }): RouteObject[] {
  const galleryRoutes: RouteObject[] = gallery
    ? [
        { path: "dev/gallery", ...galleryRoute },
        { path: "dev/gallery/:section", ...galleryRoute },
      ]
    : [];
  return [
    {
      path: "/",
      element: <Shell />,
      errorElement: <RouteError />,
      children: [
        { index: true, element: <Navigate to="/welcome" replace /> },
        { path: "welcome", element: <Welcome /> },
        { path: "chat", element: <ChatHome /> },
        {
          path: "chat/:project",
          element: (
            <Guard param="project" kind="name">
              <Chat />
            </Guard>
          ),
        },
        {
          path: "chat/:project/:conversation",
          element: (
            <Guard param="project" kind="name">
              <Chat />
            </Guard>
          ),
        },
        { path: "service", element: <Service /> },
        { path: "activity", element: <Activity /> },
        { path: "secrets", element: <Secrets /> },
        { path: "agents", element: <Agents /> },
        {
          path: "agents/:agent",
          element: (
            <Guard param="agent" kind="name">
              <Agents />
            </Guard>
          ),
        },
        {
          path: "projects/:project",
          element: (
            <Guard param="project" kind="name">
              <ProjectSettings />
            </Guard>
          ),
        },
        {
          path: "pass/:key",
          element: (
            <Guard param="key" kind="issue">
              <Pass />
            </Guard>
          ),
        },
        ...galleryRoutes,
        { path: "*", element: <NotFound /> },
      ],
    },
  ];
}
