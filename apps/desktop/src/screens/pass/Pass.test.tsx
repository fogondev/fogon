// @vitest-environment jsdom

import { createClient } from "@fogon/fogond-client";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { createMemoryRouter, RouterProvider } from "react-router";
import { afterEach, describe, expect, it, vi } from "vitest";
import { PerspectiveCharacters } from "../../app/characters.tsx";
import { FogondProvider } from "../../app/connection.tsx";
import { EventStreamProvider } from "../../app/events.tsx";
import { appRoutes } from "../../app/routes.tsx";
import { passMoment } from "./Hero.tsx";

const openUrl = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/plugin-opener", () => ({ openUrl }));

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  openUrl.mockReset();
});

const enc = new TextEncoder();
const SHA = "a".repeat(40);
const SHA2 = "b".repeat(40);
const CARD_ID = "11111111-1111-4111-8111-111111111111";

const error = (status: number, code: string) =>
  Response.json({ error: { code, message: "x" } }, { status });

type Obj = Record<string, unknown>;

function pr(over: Obj = {}): Obj {
  return {
    url: "https://github.com/fogondev/fogon/pull/7",
    number: 7,
    repo: "fogondev/fogon",
    title: "Add the waitlist",
    state: "open",
    head_sha: SHA,
    review_decision: "approved",
    ci: "passing",
    ...over,
  };
}

function pass(over: Obj = {}, issue: Obj = {}): Obj {
  return {
    issue: {
      key: "FOGO-7",
      title: "Waitlist",
      project: "fogon",
      status: "ready_for_human",
      ...issue,
    },
    github: "available",
    github_reason: null,
    prs: [pr()],
    prs_ignored: 0,
    ...over,
  };
}

function card(over: Obj = {}): Obj {
  return {
    type: "approval",
    id: CARD_ID,
    station: "developer",
    issue: "FOGO-7",
    run: "r1",
    kind: "command",
    subject: "cargo",
    reason: "command_not_allowed",
    allowable: true,
    runs_code: true,
    runs_code_reason: "project_runner",
    affects_workflow: false,
    count: 2,
    refused_at: "2026-12-10T09:00:00Z",
    status: "open",
    install: null,
    ...over,
  };
}

function verdict(over: Obj = {}): Obj {
  return {
    outcome: "pass",
    repo: "fogondev/fogon",
    number: 7,
    url: "https://github.com/fogondev/fogon/pull/7",
    title: "Add the waitlist",
    head_sha: SHA,
    checks: [
      { name: "test", state: "passing" },
      { name: "lint", state: "passing" },
    ],
    mergeability: "clean",
    criteria: [
      {
        id: "AC1",
        text: null,
        evidence: { kind: "test", text: "fogon-core check::all_green" },
        result: "passed",
      },
      {
        id: "DC1",
        text: "CI is green",
        evidence: { kind: "check", text: "lint" },
        result: "passed",
      },
    ],
    problems: [],
    waiting_on: [],
    ...over,
  };
}

function checkOf(verdicts: Obj[], over: Obj = {}): Response {
  return Response.json({
    issue: { key: "FOGO-7", title: "Waitlist", project: "fogon", status: "ready_for_human" },
    github: "available",
    github_reason: null,
    verdicts,
    ...over,
  });
}

interface Setup {
  pass?: Response | (() => Response);
  check?: Response;
  approvals?: Response | Obj[];
  merge?: (body: Obj, headers: Headers) => Response;
  allow?: (body: Obj, headers: Headers) => Response;
  dismiss?: () => Response;
}

function mount(setup: Setup = {}) {
  const calls: { method: string; path: string; body?: Obj; headers: Headers }[] = [];
  const streams: ReadableStreamDefaultController<Uint8Array>[] = [];
  const fetchFn = vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
    const url = new URL(String(input));
    const method = init?.method ?? "GET";
    const headers = new Headers(init?.headers);
    const body = typeof init?.body === "string" ? JSON.parse(init.body) : undefined;
    calls.push({ method, path: url.pathname + url.search, body, headers });
    const p = url.pathname;
    if (p === "/v1/health") {
      return Response.json({ contract_version: "2.0.0", setup_mode: false });
    }
    if (p === "/v1/events") {
      return new Response(
        new ReadableStream<Uint8Array>({
          start(controller) {
            streams.push(controller);
          },
        }),
        { status: 200 },
      );
    }
    if (p === "/v1/issues/FOGO-7/pass" && method === "GET") {
      const s = setup.pass ?? Response.json(pass());
      return typeof s === "function" ? s() : s.clone();
    }
    if (p === "/v1/issues/FOGO-7/check" && method === "GET" && setup.check) {
      return setup.check.clone();
    }
    if (p === "/v1/approvals" && method === "GET") {
      const a = setup.approvals ?? [];
      return Array.isArray(a) ? Response.json({ cards: a }) : a.clone();
    }
    if (p === "/v1/issues/FOGO-7/merge" && setup.merge) {
      return setup.merge(body ?? {}, headers);
    }
    if (p === `/v1/approvals/${CARD_ID}/allow` && setup.allow) {
      return setup.allow(body ?? {}, headers);
    }
    if (p === `/v1/approvals/${CARD_ID}/dismiss` && setup.dismiss) {
      return setup.dismiss();
    }
    return error(404, "not_found");
  });
  const client = createClient({
    provider: async () => ({
      status: "ok",
      url: "http://127.0.0.1:4711",
      token: "t".repeat(64),
      pid: 1,
      started_at: "x",
    }),
    fetch: fetchFn as unknown as typeof fetch,
  });
  const router = createMemoryRouter(appRoutes({ gallery: false }), {
    initialEntries: ["/pass/FOGO-7"],
  });
  render(
    <FogondProvider client={client}>
      <QueryClientProvider
        client={
          new QueryClient({ defaultOptions: { queries: { staleTime: Infinity, retry: false } } })
        }
      >
        <EventStreamProvider>
          <PerspectiveCharacters>
            <RouterProvider router={router} />
          </PerspectiveCharacters>
        </EventStreamProvider>
      </QueryClientProvider>
    </FogondProvider>,
  );
  let n = 0;
  const push = async (type: string, data: unknown) => {
    await waitFor(() => expect(streams.length).toBeGreaterThan(0));
    n += 1;
    await act(async () => {
      streams
        .at(-1)
        ?.enqueue(
          enc.encode(`id: a1b2c3d4-${n}\nevent: ${type}\ndata: ${JSON.stringify(data)}\n\n`),
        );
      await new Promise((r) => setTimeout(r, 5));
    });
  };
  const count = (method: string, suffix: string) =>
    calls.filter((c) => c.method === method && c.path.endsWith(suffix)).length;
  return { calls, push, count };
}

describe("the pass screen", () => {
  it("shows the PRs of an issue that passes", async () => {
    mount();
    expect(await screen.findByText("Add the waitlist")).toBeTruthy();
    expect(screen.getByText(/fogondev\/fogon #7/)).toBeTruthy();
    expect(screen.getByText("CI passing")).toBeTruthy();
    expect(screen.getByText("Review approved")).toBeTruthy();
  });

  it("headlines the page with the issue in the hero, the bar keeping the way back and the status", async () => {
    mount();
    // One headline: the issue's key and title in the hero, never a second title in the bar.
    const headline = await screen.findByRole("heading", { level: 1, name: "FOGO-7 Waitlist" });
    expect(headline.closest("[data-pass-hero]")).not.toBeNull();
    expect(screen.getAllByRole("heading", { level: 1 })).toHaveLength(1);
    expect(screen.getByRole("banner").querySelector("h1")).toBeNull();
    const back = within(screen.getByRole("navigation", { name: "Breadcrumb" }));
    expect(back.getByRole("link", { name: "Service" }).getAttribute("href")).toBe("/service");
    expect(back.getByRole("link", { name: "FOGO-7" }).getAttribute("href")).toBe(
      "/service?issue=FOGO-7",
    );
    expect(back.getByText("The pass").getAttribute("aria-current")).toBe("page");
    expect(screen.getByText("At the pass")).toBeTruthy();
  });

  it("offers one primary action, Merge, after the facts", async () => {
    mount();
    const merge = await screen.findByRole("button", { name: "Merge" });
    const prs = screen.getByRole("list", { name: "Pull requests" });
    // The decision comes after what it decides on, in reading order.
    expect(prs.compareDocumentPosition(merge) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    expect(screen.getByRole("region", { name: "Decision" })).toBeTruthy();
  });

  it("shows a failing issue and does not offer merging", async () => {
    mount({
      pass: Response.json(
        pass(
          { prs: [pr({ ci: "failing", review_decision: "changes_requested" })] },
          { status: "in_dev" },
        ),
      ),
    });
    expect(await screen.findByText("CI failing")).toBeTruthy();
    expect(screen.getByText("Changes requested")).toBeTruthy();
    const merge = screen.getByRole("button", { name: "Merge" }) as HTMLButtonElement;
    expect(merge.disabled).toBe(true);
    expect(screen.getByText(/only offered for an issue that is ready/i)).toBeTruthy();
  });

  it("renders agent text inert", async () => {
    const user = userEvent.setup();
    mount({
      pass: Response.json(
        pass(
          { prs: [pr({ title: "<img src=x onerror=alert(1)> [x](javascript:alert(1))" })] },
          { title: "<b>bold</b> https://example.com/x" },
        ),
      ),
    });
    expect(await screen.findByText(/<img src=x onerror=alert\(1\)>/)).toBeTruthy();
    expect(document.querySelector("img")).toBeNull();
    expect(document.querySelector("b")).toBeNull();
    expect(document.querySelector("a[href^='javascript']")).toBeNull();
    await user.click(screen.getByRole("link", { name: /example\.com/ }));
    expect(openUrl).toHaveBeenCalledWith("https://example.com/x");
  });

  it("opens the PR on GitHub through the opener", async () => {
    const user = userEvent.setup();
    mount();
    await user.click(await screen.findByRole("link", { name: /Open on GitHub/ }));
    expect(openUrl).toHaveBeenCalledWith("https://github.com/fogondev/fogon/pull/7");
  });

  it("refetches on pass.changed and not otherwise", async () => {
    const { count, push } = mount();
    await screen.findByText("Add the waitlist");
    expect(count("GET", "/FOGO-7/pass")).toBe(1);
    await push("pass.changed", { issue: { key: "FOGO-8" } });
    expect(count("GET", "/FOGO-7/pass")).toBe(1);
    await push("pass.changed", { issue: { key: "FOGO-7" } });
    await waitFor(() => expect(count("GET", "/FOGO-7/pass")).toBe(2));
  });

  it("shows an error notice with a retry for a failed read", async () => {
    const user = userEvent.setup();
    let fail = true;
    mount({ pass: () => (fail ? error(502, "orchestrator_unavailable") : Response.json(pass())) });
    expect(await screen.findByText("The orchestrator did not answer")).toBeTruthy();
    fail = false;
    await user.click(screen.getByRole("button", { name: "Try again" }));
    expect(await screen.findByText("Add the waitlist")).toBeTruthy();
  });

  it("says when the daemon does not know the issue", async () => {
    mount({ pass: error(404, "not_found") });
    expect(await screen.findByText("Fogón does not know this issue")).toBeTruthy();
  });

  it("sends the issue to setup when the kitchen is not set up", async () => {
    mount({ pass: error(409, "setup_required") });
    expect(await screen.findByText("Fogón is not set up yet")).toBeTruthy();
  });
});

describe("merging", () => {
  it("asks for confirmation, then posts the exact PRs and head with an Idempotency-Key", async () => {
    const user = userEvent.setup();
    const { calls, count } = mount({
      pass: Response.json(
        pass({
          prs: [
            pr(),
            pr({ number: 8, url: "https://github.com/fogondev/web/pull/8", head_sha: SHA2 }),
          ],
        }),
      ),
      merge: () =>
        Response.json({
          issue: "FOGO-7",
          status: "done",
          prs: [
            { url: "https://github.com/fogondev/fogon/pull/7", result: "merged", message: null },
            {
              url: "https://github.com/fogondev/web/pull/8",
              result: "already_merged",
              message: null,
            },
          ],
        }),
    });
    await user.click(await screen.findByRole("button", { name: "Merge" }));
    expect(count("POST", "/merge")).toBe(0);
    const dialog = within(await screen.findByRole("dialog"));
    expect(dialog.getByText(new RegExp(SHA.slice(0, 7)))).toBeTruthy();
    expect(dialog.getByText(new RegExp(SHA2.slice(0, 7)))).toBeTruthy();
    await user.click(dialog.getByRole("button", { name: "Merge 2 pull requests" }));
    await screen.findByText(/already_merged|Already merged/);
    const post = calls.find((c) => c.method === "POST" && c.path.endsWith("/merge"));
    expect(post?.body).toEqual({
      expected_status: "ready_for_human",
      prs: [
        { url: "https://github.com/fogondev/fogon/pull/7", head_sha: SHA },
        { url: "https://github.com/fogondev/web/pull/8", head_sha: SHA2 },
      ],
    });
    expect(post?.headers.get("Idempotency-Key")).toMatch(/^[A-Za-z0-9-]{1,64}$/);
  });

  it("shows the per-PR failures of a 207 and keeps the issue where it was", async () => {
    const user = userEvent.setup();
    mount({
      merge: () =>
        Response.json(
          {
            issue: "FOGO-7",
            status: "ready_for_human",
            prs: [
              {
                url: "https://github.com/fogondev/fogon/pull/7",
                result: "failed",
                message: "<b>head moved</b>",
              },
            ],
          },
          { status: 207 },
        ),
    });
    await user.click(await screen.findByRole("button", { name: "Merge" }));
    await user.click(await screen.findByRole("button", { name: "Merge 1 pull request" }));
    expect(await screen.findByText(/<b>head moved<\/b>/)).toBeTruthy();
    expect(document.querySelector("b")).toBeNull();
  });

  it("on 409 says it changed and refreshes the pass", async () => {
    const user = userEvent.setup();
    const { count } = mount({ merge: () => error(409, "conflict") });
    await user.click(await screen.findByRole("button", { name: "Merge" }));
    await user.click(await screen.findByRole("button", { name: "Merge 1 pull request" }));
    expect(await screen.findByText("This changed since you looked")).toBeTruthy();
    await waitFor(() => expect(count("GET", "/FOGO-7/pass")).toBe(2));
  });

  it("disables the action with a note when the daemon does not serve the route", async () => {
    const user = userEvent.setup();
    mount();
    await user.click(await screen.findByRole("button", { name: "Merge" }));
    await user.click(await screen.findByRole("button", { name: "Merge 1 pull request" }));
    expect(await screen.findByText(/does not serve merging yet/i)).toBeTruthy();
    expect((screen.getByRole("button", { name: "Merge" }) as HTMLButtonElement).disabled).toBe(
      true,
    );
  });
});

describe("approval cards", () => {
  it("lists the open cards of this issue only, with the warning before Allow always", async () => {
    mount({
      approvals: [
        card(),
        card({ id: "22222222-2222-4222-8222-222222222222", issue: "FOGO-9", subject: "make" }),
      ],
    });
    expect(await screen.findByText(/Developer was refused/)).toBeTruthy();
    expect(screen.getByText("cargo")).toBeTruthy();
    expect(screen.queryByText("make")).toBeNull();
    expect(screen.getByText(/it runs the repository's build scripts/i)).toBeTruthy();
    expect(screen.getByRole("button", { name: "Allow always" })).toBeTruthy();
    expect(screen.getByRole("button", { name: "Deny" })).toBeTruthy();
    // Deny and Allow always stay near the refusal they answer: the list holds the first of the two columns.
    const list = screen.getByRole("list", { name: "Approval cards" });
    expect(list.closest("[class*='@5xl:max-w-[calc(50%-0.375rem)]']")).not.toBeNull();
  });

  it("does not offer Allow always for a card that is not allowable", async () => {
    mount({ approvals: [card({ allowable: false, kind: "structural", subject: null })] });
    await screen.findByText(/Developer was refused/);
    expect(screen.queryByRole("button", { name: "Allow always" })).toBeNull();
    expect(screen.getByRole("button", { name: "Deny" })).toBeTruthy();
  });

  it("allows always after confirming, posts the station, and shows the reinstall command", async () => {
    const user = userEvent.setup();
    const { calls } = mount({
      approvals: [card()],
      allow: () =>
        Response.json({
          card: card({ status: "allowed", install: "pending_install" }),
          rule: { command: "cargo" },
          reinstall_command: "sudo -u fogon -H fogon permissions install",
        }),
    });
    await user.click(await screen.findByRole("button", { name: "Allow always" }));
    const dialog = within(await screen.findByRole("dialog"));
    await user.click(dialog.getByRole("button", { name: "Allow always" }));
    expect(await screen.findByText(/sudo -u fogon -H fogon permissions install/)).toBeTruthy();
    const post = calls.find((c) => c.method === "POST" && c.path.endsWith("/allow"));
    expect(post?.body).toEqual({ station: "developer" });
    expect(post?.headers.get("Idempotency-Key")).toBeTruthy();
  });

  it("denies a card through dismiss", async () => {
    const user = userEvent.setup();
    const { count } = mount({
      approvals: [card()],
      dismiss: () => Response.json(card({ status: "dismissed" })),
    });
    await user.click(await screen.findByRole("button", { name: "Deny" }));
    await waitFor(() => expect(count("POST", "/dismiss")).toBe(1));
  });

  it("says nothing is served when the approvals route is missing", async () => {
    mount({ approvals: error(404, "not_found") });
    await screen.findByText("Add the waitlist");
    expect(await screen.findByText(/does not serve approvals yet/i)).toBeTruthy();
  });

  it("refreshes the cards on approval.created", async () => {
    const { count, push } = mount({ approvals: [] });
    await screen.findByText("Add the waitlist");
    await waitFor(() => expect(count("GET", "/v1/approvals?status=open")).toBe(1));
    await push("approval.created", { project: "fogon", card: card() });
    await waitFor(() => expect(count("GET", "/v1/approvals?status=open")).toBe(2));
  });
});

describe("the pass's moment", () => {
  it("calls the order by what the pull requests say, and Ember wears it", () => {
    const moment = (over: Obj = {}, issue: Obj = {}) =>
      passMoment(pass(over, issue) as unknown as Parameters<typeof passMoment>[0]);
    expect(moment()).toMatchObject({ call: "Order up: ready to taste", face: "happy" });
    expect(moment({ prs: [pr(), pr({ number: 8 })] }).lede).toBe(
      "2 pull requests linked. Merge them together.",
    );
    expect(moment({ prs: [pr({ ci: "pending" })] })).toMatchObject({
      call: "Order up: CI is still running",
      face: "curious",
    });
    expect(moment({ prs: [pr({ ci: "failing" })] })).toMatchObject({
      call: "Order up: a check is failing",
      face: "worried",
    });
    expect(moment({ prs: [pr({ state: "merged" })] }).call).toBe("Order up: nothing to merge yet");
    expect(moment({ github: "unavailable", prs: [] }).call).toBe(
      "Order up: GitHub is out of reach",
    );
    expect(moment({}, { status: "in_dev" })).toMatchObject({
      call: "Not at the pass yet",
      face: "focused",
    });
  });

  it("puts the issue over the facts with the call as its status line, no kicker above it", async () => {
    mount();
    const hero = (await screen.findByText("Order up: ready to taste")).closest("[data-pass-hero]");
    expect(hero?.textContent).toBe(
      "FOGO-7 WaitlistOrder up: ready to taste 1 pull request linked.",
    );
    // The headline is the first text of the hero: nothing sits above it.
    const heading = within(hero as HTMLElement).getByRole("heading", { level: 1 });
    expect(heading.previousElementSibling).toBeNull();
    const status = within(hero as HTMLElement).getByRole("status");
    expect(heading.compareDocumentPosition(status) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    expect(status.querySelector("[data-status-dot]")).not.toBeNull();
    expect(hero?.querySelector("svg[data-ember]")).not.toBeNull();
  });
});

describe("your call, beside the facts on a wide window", () => {
  const saved = window.matchMedia;
  afterEach(() => {
    window.matchMedia = saved;
  });

  function windowOf(width: number) {
    window.matchMedia = ((query: string) => {
      const min = /min-width:\s*([\d.]+)px/.exec(query);
      return {
        matches: min !== null && width >= Number(min[1]),
        media: query,
        addEventListener: () => {},
        removeEventListener: () => {},
      };
    }) as unknown as typeof window.matchMedia;
  }

  it("decides in a card at the top of the aside, Merge first, the same decisions", async () => {
    windowOf(1440);
    const user = userEvent.setup();
    const { count } = mount();
    const aside = await screen.findByRole("complementary", { name: "Your call" });
    const decision = within(aside).getByRole("region", { name: "Decision" });
    const [merge] = within(decision).getAllByRole("button");
    expect(merge?.textContent).toBe("Merge");
    // One decision on the page: no pinned bar under the facts as well.
    expect(screen.getAllByRole("region", { name: "Decision" })).toHaveLength(1);
    await user.click(merge as HTMLElement);
    expect(await screen.findByRole("dialog")).toBeTruthy();
    expect(count("POST", "/merge")).toBe(0);
  });

  it("composes the facts and your call as one frame, the lists sharing two columns and their edges", async () => {
    windowOf(2560);
    mount();
    const aside = await screen.findByRole("complementary", { name: "Your call" });
    const main = screen.getByRole("main");
    // A page about one issue: held at the focus measure, centred, with your call right beside the facts.
    expect(main.dataset.pageWidth).toBe("focus");
    const frame = main.querySelector("[data-page-frame]") as HTMLElement;
    expect(frame.contains(aside)).toBe(true);
    // PS-3: the pull requests list holds the two-column grid.
    for (const name of ["Pull requests"]) {
      const list = screen.getByRole("list", { name });
      expect(list.className).toContain("grid-cols-1");
      expect(list.className).toContain("@5xl:grid-cols-2");
    }
  });

  it("keeps Merge enabled while CI runs, as the bar does", async () => {
    windowOf(1440);
    mount({ pass: Response.json(pass({ prs: [pr({ ci: "pending" })] })) });
    const aside = await screen.findByRole("complementary", { name: "Your call" });
    const merge = within(aside).getByRole("button", { name: "Merge" }) as HTMLButtonElement;
    expect(merge.disabled).toBe(false);
  });
});

describe("the final check on the pass", () => {
  it("shows a passing verdict with its checks, its criteria and a link to merge on GitHub", async () => {
    const user = userEvent.setup();
    mount({ check: checkOf([verdict()]) });
    const card = await screen.findByRole("listitem", { name: "Final check of fogondev/fogon #7" });
    const inside = within(card);
    expect(inside.getByText("Check passed")).toBeTruthy();
    const checks = within(inside.getByRole("list", { name: "Checks of fogondev/fogon #7" }));
    expect(checks.getByText("test")).toBeTruthy();
    expect(checks.getAllByText("Passing")).toHaveLength(2);
    expect(checks.getByText("No conflict")).toBeTruthy();
    const table = within(inside.getByRole("table", { name: "Criteria of fogondev/fogon #7" }));
    expect(table.getByText("AC1")).toBeTruthy();
    expect(table.getByText("CI is green")).toBeTruthy();
    expect(table.getByText("Test fogon-core check::all_green")).toBeTruthy();
    expect(table.getByText("Check lint")).toBeTruthy();
    expect(table.getAllByText("Passed")).toHaveLength(2);
    // The app does not merge from the verdict: it links to the pull request.
    await user.click(inside.getByRole("link", { name: /Merge on GitHub/ }));
    expect(openUrl).toHaveBeenCalledWith("https://github.com/fogondev/fogon/pull/7");
  });

  it("shows what to fix on a failing verdict, a criterion without evidence included", async () => {
    mount({
      check: checkOf([
        verdict({
          outcome: "fail",
          checks: [
            { name: "test", state: "failing" },
            { name: "lint", state: "passing" },
          ],
          mergeability: "conflict",
          criteria: [
            { id: "AC1", text: null, evidence: null, result: "invalid" },
            {
              id: "AC2",
              text: null,
              evidence: { kind: "not_run", text: "a human tastes it" },
              result: "not_run",
            },
          ],
          problems: [
            { issue: "required check test failed", fix: "make the check pass" },
            { issue: "conflict with develop", fix: "rebase" },
          ],
        }),
      ]),
    });
    const card = await screen.findByRole("listitem", { name: "Final check of fogondev/fogon #7" });
    const inside = within(card);
    expect(inside.getByText("Needs a fix")).toBeTruthy();
    expect(inside.getByText(/2 things need a fix/)).toBeTruthy();
    expect(inside.getByText("required check test failed")).toBeTruthy();
    expect(inside.getByText("conflict with develop")).toBeTruthy();
    expect(inside.getByText("Failing")).toBeTruthy();
    expect(inside.getByText("Conflict with the base")).toBeTruthy();
    expect(inside.getByText("No evidence")).toBeTruthy();
    expect(inside.getByText("Nothing named")).toBeTruthy();
    expect(inside.getByText("You confirm")).toBeTruthy();
    expect(inside.getByText("Not run: a human tastes it")).toBeTruthy();
    expect(inside.getByRole("link", { name: /Open on GitHub/ })).toBeTruthy();
    expect(inside.queryByRole("link", { name: /Merge on GitHub/ })).toBeNull();
  });

  it("shows a pending verdict with what it waits for", async () => {
    mount({
      check: checkOf([
        verdict({
          outcome: "pending",
          checks: [
            { name: "test", state: "pending" },
            { name: "lint", state: "missing" },
          ],
          mergeability: "unknown",
          waiting_on: ["check test is running", "check lint has not reported"],
          criteria: [
            { id: "AC1", text: null, evidence: { kind: "test", text: "a b" }, result: "pending" },
          ],
        }),
      ]),
    });
    const card = await screen.findByRole("listitem", { name: "Final check of fogondev/fogon #7" });
    const inside = within(card);
    expect(inside.getByText("Check running")).toBeTruthy();
    const waiting = within(inside.getByRole("list", { name: "Waiting on" }));
    expect(waiting.getByText("check test is running")).toBeTruthy();
    expect(inside.getByText("Not reported")).toBeTruthy();
    expect(inside.getByText("GitHub is checking")).toBeTruthy();
    expect(inside.getByText("Waiting")).toBeTruthy();
  });

  it("says when there is nothing to check, when GitHub is out of reach and when the check fails to load", async () => {
    mount({ check: checkOf([]) });
    expect(await screen.findByText("Nothing to check yet")).toBeTruthy();
    cleanup();
    mount({ check: checkOf([], { github: "unavailable", github_reason: "gh_signed_out" }) });
    expect(await screen.findByText("The final check waits for GitHub")).toBeTruthy();
    cleanup();
    mount({ check: error(502, "orchestrator_unavailable") });
    expect(await screen.findByText("Add the waitlist")).toBeTruthy();
    expect(screen.queryByText("Final check")).toBeNull();
  });

  it("renders the text of the verdict inert", async () => {
    mount({
      check: checkOf([
        verdict({
          outcome: "fail",
          problems: [{ issue: "<img src=x onerror=alert(1)> failed", fix: "x" }],
          criteria: [{ id: "DC1", text: "<b>bold</b>", evidence: null, result: "invalid" }],
        }),
      ]),
    });
    expect(await screen.findByText(/<img src=x onerror=alert\(1\)> failed/)).toBeTruthy();
    expect(document.querySelector("img")).toBeNull();
    expect(document.querySelector("b")).toBeNull();
  });
});
