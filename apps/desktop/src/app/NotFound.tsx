import { Link } from "react-router";

/** Shown for an unknown route or a route parameter that fails validation. */
export function NotFound() {
  return (
    <main className="p-8" data-testid="not-found">
      <h1>Page not found</h1>
      <p className="mt-2 text-ink-muted">There is nothing at this address.</p>
      <p className="mt-4">
        <Link className="underline" to="/welcome">
          Back to the start
        </Link>
      </p>
    </main>
  );
}
