// @vitest-environment jsdom

import { createClient } from "@fogon/fogond-client";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, render, screen, waitFor, within } from "@testing-library/react";
import { createMemoryRouter, RouterProvider } from "react-router";
import { afterEach, describe, expect, it } from "vitest";
import { FogondProvider } from "./connection.tsx";
import { EventStreamProvider } from "./events.tsx";
import { appRoutes } from "./routes.tsx";

afterEach(cleanup);

function renderAt(path: string, gallery = false) {
  const router = createMemoryRouter(appRoutes({ gallery }), { initialEntries: [path] });
  const client = createClient({
    provider: async () => ({ status: "not_running", reason: "missing_file" }),
  });
  return render(
    <FogondProvider client={client}>
      <QueryClientProvider client={new QueryClient()}>
        <EventStreamProvider>
          <RouterProvider router={router} />
        </EventStreamProvider>
      </QueryClientProvider>
    </FogondProvider>,
  );
}

describe("the shell", () => {
  it("renders the sidebar with the projects and the four sections", () => {
    renderAt("/service");
    const nav = screen.getByRole("navigation", { name: "Kitchen" });
    for (const label of ["Service", "The line", "Activity", "Brigade"]) {
      expect(within(nav).getByRole("link", { name: label })).toBeTruthy();
    }
    const projects = screen.getByRole("navigation", { name: "Projects" });
    expect(within(projects).getByRole("button", { name: /Open folder/ })).toBeTruthy();
  });

  it("opens on the welcome screen", () => {
    renderAt("/");
    expect(screen.getByRole("heading", { level: 1, name: "Welcome to Fogón" })).toBeTruthy();
  });
});

describe("routes", () => {
  const screens: [string, string][] = [
    ["/welcome", "Welcome to Fogón"],
    ["/chat/fogon", "Chief of Staff"],
    ["/service", "Service"],
    ["/line", "The line"],
    ["/line/developer", "Developer"],
    ["/activity", "Activity"],
    ["/brigade", "Brigade"],
    // The roster holds the screen's title; the picked station is its profile's heading beside it.
    ["/brigade/architect", "Brigade"],
    ["/pass/FOGO-152", "The pass"],
  ];

  for (const [path, title] of screens) {
    it(`${path} renders its screen`, () => {
      renderAt(path);
      expect(screen.getByRole("heading", { level: 1, name: title })).toBeTruthy();
    });
  }

  it("/brigade/architect opens that station's profile beside the roster", () => {
    renderAt("/brigade/architect");
    expect(screen.getByRole("heading", { level: 2, name: "Architect" })).toBeTruthy();
  });

  it("renders not-found for an unknown route", () => {
    renderAt("/nope");
    expect(screen.getByTestId("not-found")).toBeTruthy();
  });

  it("renders not-found for a route parameter that fails validation", () => {
    for (const path of [
      "/chat/Bad_Name",
      "/line/-x",
      "/brigade/a..b",
      "/pass/fogo-1",
      "/pass/FOGO-1%2F2",
    ]) {
      cleanup();
      renderAt(path);
      expect(screen.getByTestId("not-found"), path).toBeTruthy();
    }
  });

  it("has no gallery route unless it is enabled", () => {
    renderAt("/dev/gallery");
    expect(screen.getByTestId("not-found")).toBeTruthy();
  });
});

describe("/dev/gallery", () => {
  it("renders the tokens page with swatches, the type scale and the control heights, with no daemon", async () => {
    renderAt("/dev/gallery", true);
    const gallery = await screen.findByTestId("gallery");
    expect(within(gallery).getByText("surface-background")).toBeTruthy();
    expect(within(gallery).getByText("#0E0B09")).toBeTruthy();
    expect(within(gallery).getByRole("heading", { name: "Type scale" })).toBeTruthy();
    expect(within(gallery).getByText("body · 14px")).toBeTruthy();
    expect(within(gallery).getByText("default · 36px")).toBeTruthy();
  });

  it("shows the light palette for ?theme=light and passes ?fixture through", async () => {
    renderAt("/dev/gallery/tokens?theme=light&fixture=base", true);
    const gallery = await screen.findByTestId("gallery");
    expect(within(gallery).getByText("#FAF7F4")).toBeTruthy();
    expect(gallery.getAttribute("data-fixture")).toBe("base");
    // The gallery applies the theme in an effect, which may run after the page is found.
    await waitFor(() => expect(document.documentElement.getAttribute("data-theme")).toBe("light"));
  });

  it("renders not-found for an unknown section", async () => {
    renderAt("/dev/gallery/unknown", true);
    expect(await screen.findByTestId("not-found")).toBeTruthy();
  });
});
