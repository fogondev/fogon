import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { useState } from "react";
import { createBrowserRouter } from "react-router";
import { RouterProvider } from "react-router/dom";
import { PerspectiveCharacters } from "./characters.tsx";
import { createAppClient, FogondProvider } from "./connection.tsx";
import { EventStreamProvider } from "./events.tsx";
import { GALLERY_ENABLED } from "./features.ts";
import { appRoutes } from "./routes.tsx";

const client = createAppClient();
const router = createBrowserRouter(appRoutes({ gallery: GALLERY_ENABLED }));

/** The app: the query cache, the router and the role characters. */
export function App() {
  // Events keep the read models fresh (a later part), so queries never go stale by time.
  const [queryClient] = useState(
    () => new QueryClient({ defaultOptions: { queries: { staleTime: Number.POSITIVE_INFINITY } } }),
  );
  return (
    <FogondProvider client={client}>
      <QueryClientProvider client={queryClient}>
        <EventStreamProvider>
          <PerspectiveCharacters>
            <RouterProvider router={router} />
          </PerspectiveCharacters>
        </EventStreamProvider>
      </QueryClientProvider>
    </FogondProvider>
  );
}
