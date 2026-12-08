import { isRouteErrorResponse, useRouteError } from "react-router";
import { NotFound } from "./NotFound.tsx";

/**
 * The error boundary of the route tree. It shows a fixed message and never the error's text: errors can carry
 * request data, and the token must not reach the screen.
 */
export function RouteError() {
  const error = useRouteError();
  if (isRouteErrorResponse(error) && error.status === 404) {
    return <NotFound />;
  }
  return (
    <main className="p-8" role="alert" data-testid="route-error">
      <h1>Something went wrong</h1>
      <p className="mt-2 text-ink-muted">
        Reload the app. If it keeps happening, tell the Chief of Staff.
      </p>
    </main>
  );
}
