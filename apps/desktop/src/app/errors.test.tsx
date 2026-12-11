// @vitest-environment jsdom

import { FogondError } from "@fogon/fogond-client";
import { cleanup, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { createMemoryRouter, RouterProvider } from "react-router";
import { afterEach, describe, expect, it, vi } from "vitest";
import { codeOf, FogondErrorNotice, type FogondErrorWords } from "./errors.tsx";

afterEach(cleanup);

const WORDS: FogondErrorWords = {
  what: "The line",
  setup: "The line shows up",
  codes: {
    not_found: {
      title: "Fogón does not know this station",
      body: "Check the agent name, or go back to the line.",
    },
  },
};

function show(error: unknown, onRetry?: () => void, words: FogondErrorWords = WORDS) {
  const router = createMemoryRouter(
    [
      {
        path: "/",
        element: <FogondErrorNotice error={error} onRetry={onRetry} words={words} />,
      },
      { path: "/welcome", element: <p>welcome</p> },
    ],
    { initialEntries: ["/"] },
  );
  render(<RouterProvider router={router} />);
  return router;
}

const failure = (code: string, status = 500) => new FogondError(code, status);

describe("codeOf", () => {
  it("is the error code of a fogond error, and unknown for anything else", () => {
    expect(codeOf(failure("not_found", 404))).toBe("not_found");
    expect(codeOf(new Error("boom"))).toBe("unknown");
    expect(codeOf(null)).toBe("unknown");
  });
});

describe("FogondErrorNotice", () => {
  it("sends setup_required to the setup screen through a router link styled as a button", async () => {
    const user = userEvent.setup();
    const router = show(failure("setup_required", 409));
    expect(screen.getByText("Fogón is not set up yet")).toBeTruthy();
    expect(screen.getByText("The line shows up once the kitchen is set up.")).toBeTruthy();
    const link = screen.getByRole("link", { name: "Go to setup" });
    expect(link.getAttribute("href")).toBe("/welcome");
    // `Button asChild`: the link carries the button's shape, not a hand-made underline.
    expect(link.className).toContain("rounded-control");
    expect(link.className).not.toContain("underline");
    await user.click(link);
    expect(router.state.location.pathname).toBe("/welcome");
  });

  it("says The orchestrator did not answer and offers to try again", async () => {
    const user = userEvent.setup();
    const onRetry = vi.fn();
    show(failure("orchestrator_unavailable", 502), onRetry);
    expect(screen.getByText("The orchestrator did not answer")).toBeTruthy();
    await user.click(screen.getByRole("button", { name: "Try again" }));
    expect(onRetry).toHaveBeenCalledOnce();
  });

  it("uses the screen's own words for the codes it names", () => {
    show(failure("not_found", 404), vi.fn());
    expect(screen.getByText("Fogón does not know this station")).toBeTruthy();
    expect(screen.getByText("Check the agent name, or go back to the line.")).toBeTruthy();
    // Retrying cannot find what does not exist.
    expect(screen.queryByRole("button", { name: "Try again" })).toBeNull();
  });

  it("names what failed and the code for anything else, with Try again", () => {
    show(new Error("boom"), vi.fn());
    expect(screen.getByText("The line failed")).toBeTruthy();
    expect(screen.getByText("Something went wrong talking to the daemon (unknown).")).toBeTruthy();
    expect(screen.getByRole("button", { name: "Try again" })).toBeTruthy();
  });

  it("offers no Try again when the screen has nothing to retry", () => {
    show(failure("internal"));
    expect(screen.getByText("The line failed")).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Try again" })).toBeNull();
  });

  it("takes a screen's title for a failure of its own", () => {
    show(failure("internal"), vi.fn(), { ...WORDS, failed: "The runs failed to load" });
    expect(screen.getByText("The runs failed to load")).toBeTruthy();
  });
});
