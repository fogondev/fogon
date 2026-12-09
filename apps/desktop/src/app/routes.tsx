import type { ReactNode } from "react";
import { Navigate, type RouteObject, useParams } from "react-router";
import { Activity } from "../screens/activity/Activity.tsx";
import { Brigade } from "../screens/brigade/Brigade.tsx";
import { Chat } from "../screens/chat/Chat.tsx";
import { Line } from "../screens/line/Line.tsx";
import { Pass } from "../screens/pass/Pass.tsx";
import { Service } from "../screens/service/Service.tsx";
import { SetupPage } from "../screens/setup/SetupPage.tsx";
import { Welcome } from "../screens/welcome/Welcome.tsx";
import { NotFound } from "./NotFound.tsx";
import { isIssueKey, isName } from "./params.ts";
import { RouteError } from "./RouteError.tsx";
import { Shell } from "./Shell.tsx";

/** Renders `children` only when the route parameter is valid; otherwise not-found. */
function Guard({
  param,
  kind,
  children,
}: {
  param: string;
  kind: "name" | "issue";
  children: ReactNode;
}) {
  const value = useParams()[param];
  const valid = kind === "name" ? isName(value) : isIssueKey(value);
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
        {
          path: "chat/:project",
          element: (
            <Guard param="project" kind="name">
              <Chat />
            </Guard>
          ),
        },
        { path: "setup", element: <SetupPage /> },
        { path: "service", element: <Service /> },
        { path: "line", element: <Line /> },
        {
          path: "line/:agent",
          element: (
            <Guard param="agent" kind="name">
              <Line />
            </Guard>
          ),
        },
        { path: "activity", element: <Activity /> },
        { path: "brigade", element: <Brigade /> },
        {
          path: "brigade/:agent",
          element: (
            <Guard param="agent" kind="name">
              <Brigade />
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
