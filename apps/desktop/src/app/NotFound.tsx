import { Button, EmptyState, Page } from "@fogon/ui";
import { Link } from "react-router";

/** Shown for an unknown route or a route parameter that fails validation. */
export function NotFound() {
  return (
    <Page fill data-testid="not-found">
      <EmptyState
        variant="page"
        title="Page not found"
        description="There is nothing at this address."
        action={
          <Button asChild>
            <Link to="/welcome">Back to the start</Link>
          </Button>
        }
      />
    </Page>
  );
}
