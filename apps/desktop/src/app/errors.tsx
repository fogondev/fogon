import { FogondError } from "@fogon/fogond-client";
import { Button, Notice, type NoticeTone } from "@fogon/ui";
import type { ReactNode } from "react";
import { Link } from "react-router";

/** The error `code` of a failed request to fogond; `unknown` for anything that is not a fogond error. */
export function codeOf(error: unknown): string {
  return error instanceof FogondError ? error.code : "unknown";
}

/** A screen's own words for one error code. */
export interface ErrorCodeWords {
  title: string;
  body: ReactNode;
  tone?: NoticeTone;
  /** Offer "Try again" (default `false`: a code a screen names is usually one a retry cannot fix). */
  retry?: boolean;
}

/** What a screen says when a read from fogond fails. */
export interface FogondErrorWords {
  /** What failed, as a sentence's subject: "The line" gives "The line failed". */
  what: string;
  /** What appears once the kitchen is set up: "The line shows up" gives "The line shows up once the kitchen is set up." */
  setup: string;
  /** The title for any other failure, when "<what> failed" does not fit ("The runs failed to load"). */
  failed?: string;
  /** Codes of the screen's own routes (`not_found`, `not_allowed`, `refused`…), in its words. */
  codes?: Record<string, ErrorCodeWords>;
}

/**
 * A failed read in words, the same on every screen: setup goes to `/welcome`, the orchestrator's silence and any other
 * failure offer "Try again" (when the screen has something to retry), and a screen adds the codes of its own routes.
 */
export function FogondErrorNotice({
  error,
  onRetry,
  words,
}: {
  error: unknown;
  onRetry?: (() => void) | undefined;
  words: FogondErrorWords;
}) {
  const code = codeOf(error);
  const retry =
    onRetry === undefined ? undefined : (
      <Button size="sm" onClick={onRetry}>
        Try again
      </Button>
    );
  const own = words.codes?.[code];
  if (own !== undefined) {
    return (
      <Notice tone={own.tone} title={own.title} action={own.retry === true ? retry : undefined}>
        {own.body}
      </Notice>
    );
  }
  switch (code) {
    case "setup_required":
      return (
        <Notice
          title="Fogón is not set up yet"
          action={
            <Button asChild size="sm">
              <Link to="/welcome">Go to setup</Link>
            </Button>
          }
        >
          {`${words.setup} once the kitchen is set up.`}
        </Notice>
      );
    case "orchestrator_unavailable":
      return (
        <Notice title="The orchestrator did not answer" action={retry}>
          Fogón could not reach the orchestrator. Nothing was lost; try again in a moment.
        </Notice>
      );
    default:
      return (
        <Notice title={words.failed ?? `${words.what} failed`} action={retry}>
          {`Something went wrong talking to the daemon (${code}).`}
        </Notice>
      );
  }
}
