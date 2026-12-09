// @vitest-environment jsdom
import { createClient } from "@fogon/fogond-client";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it, vi } from "vitest";
import { FogondProvider } from "../../app/connection.tsx";
import { fixFor } from "./fixes.ts";
import { displayUrl, SetupChecks } from "./SetupChecks.tsx";

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

type Answer = { status?: number; body: unknown } | (() => Promise<Response>);

const CHECK = {
  providers: [
    { name: "claude", installed: true, signed_in: true },
    { name: "codex", installed: true, signed_in: false },
    { name: "gemini", installed: false, signed_in: null },
  ],
  gh: { installed: true, signed_in: true },
};
const ORCH = { url: "http://multica.local", workspace: "kitchen", token_stored: true };
const KITCHEN = {
  orchestrator: { kind: "multica", url: "http://multica.local", workspace: "kitchen" },
  projects: [{ name: "fogon", repos: [], team: [] }],
  agents: [{}, {}],
  runtimes: [{}, {}, {}],
};

function mount(answers: Record<string, Answer>, setupMode = false) {
  const calls: string[] = [];
  const fetchFn = vi.fn(async (input: string | URL | Request) => {
    const url = String(input);
    const path = url.replace("http://127.0.0.1:1", "");
    if (path === "/v1/health") {
      return Response.json({ contract_version: "1.3.0", setup_mode: setupMode });
    }
    calls.push(path);
    const answer = answers[path];
    if (answer === undefined) {
      return Response.json({ error: { code: "not_found", message: "x" } }, { status: 404 });
    }
    if (typeof answer === "function") {
      return answer();
    }
    return Response.json(answer.body, { status: answer.status ?? 200 });
  }) as unknown as typeof fetch;
  const client = createClient({
    provider: async () => ({
      status: "ok",
      url: "http://127.0.0.1:1",
      token: "t".repeat(64),
      pid: 1,
      started_at: "2026-12-09T12:00:00Z",
    }),
    fetch: fetchFn,
  });
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  render(
    <FogondProvider client={client}>
      <QueryClientProvider client={queryClient}>
        <SetupChecks setupMode={setupMode} />
      </QueryClientProvider>
    </FogondProvider>,
  );
  return { calls, queryClient };
}

const BASE: Record<string, Answer> = {
  "/v1/setup/check": { body: CHECK },
  "/v1/setup/orchestrator": { body: ORCH },
  "/v1/kitchen": { body: KITCHEN },
};

describe("fixFor (AC26c)", () => {
  it("maps every row of the table", () => {
    expect(fixFor("claude", { installed: false, signedIn: null })?.command).toBe(
      "npm install -g @anthropic-ai/claude-code",
    );
    expect(fixFor("claude", { installed: true, signedIn: false })?.command).toBe("claude login");
    expect(fixFor("codex", { installed: false, signedIn: null })?.command).toBe(
      "npm install -g @openai/codex",
    );
    expect(fixFor("codex", { installed: true, signedIn: false })?.command).toBe("codex login");
    expect(fixFor("gemini", { installed: false, signedIn: null })?.command).toBe(
      "npm install -g @google/gemini-cli",
    );
    expect(fixFor("gh", { installed: false, signedIn: false })?.command).toBe("brew install gh");
    expect(fixFor("gh", { installed: true, signedIn: false })?.command).toBe("gh auth login");
    expect(fixFor("orchestrator", { setupMode: true, tokenStored: false })?.command).toBe(
      "fogon init",
    );
    expect(fixFor("orchestrator", { setupMode: false, tokenStored: false })?.command).toBe(
      "fogon login",
    );
  });

  it("gives no fix for every other state", () => {
    expect(fixFor("claude", { installed: true, signedIn: true })).toBeUndefined();
    expect(fixFor("claude", { installed: true, signedIn: null })).toBeUndefined();
    expect(fixFor("gemini", { installed: true, signedIn: null })).toBeUndefined();
    expect(fixFor("gh", { installed: true, signedIn: true })).toBeUndefined();
    expect(fixFor("orchestrator", { setupMode: false, tokenStored: true })).toBeUndefined();
    expect(fixFor("mystery", { installed: false, signedIn: null })).toBeUndefined();
    expect(fixFor("mystery", { setupMode: true, tokenStored: false })).toBeUndefined();
  });
});

describe("the stove (AC26)", () => {
  it("shows chips and the fix exactly where the table has one", async () => {
    mount({
      ...BASE,
      "/v1/setup/check": {
        body: {
          providers: [
            { name: "claude", installed: true, signed_in: true },
            { name: "codex", installed: true, signed_in: false },
            { name: "gemini", installed: true, signed_in: null },
            { name: "mystery", installed: false, signed_in: null },
          ],
          gh: { installed: false, signed_in: false },
        },
      },
    });
    expect(await screen.findByText("Codex")).toBeTruthy();
    expect(screen.getByText("Not signed in")).toBeTruthy();
    expect(screen.getByText("codex login")).toBeTruthy();
    expect(screen.getByText("Signed in: unknown")).toBeTruthy();
    expect(screen.getByText("mystery")).toBeTruthy();
    expect(screen.getByText("brew install gh")).toBeTruthy();
    expect(screen.queryByText("claude login")).toBeNull();
    expect(screen.queryByText(/gemini/)).toBeNull();
  });

  it("copies exactly the row's command and marks that row only (AC26c)", async () => {
    const user = userEvent.setup();
    const writeText = vi.spyOn(navigator.clipboard, "writeText").mockResolvedValue();
    mount({
      ...BASE,
      "/v1/setup/check": {
        body: {
          providers: [
            { name: "claude", installed: false, signed_in: null },
            { name: "codex", installed: false, signed_in: null },
          ],
          gh: { installed: true, signed_in: true },
        },
      },
    });
    await screen.findByText("npm install -g @openai/codex");
    const buttons = screen.getAllByRole("button", { name: "Copy" });
    await user.click(buttons[1] as HTMLElement);
    expect(writeText).toHaveBeenCalledWith("npm install -g @openai/codex");
    expect(await screen.findAllByRole("button", { name: "Copied" })).toHaveLength(1);
    expect(screen.getAllByRole("button", { name: "Copy" })).toHaveLength(1);
  });
});

describe("the orchestrator (AC26b)", () => {
  it("shows setup mode with the init fix and asks for no kitchen or doctor (AC27b)", async () => {
    const { calls } = mount(
      {
        ...BASE,
        "/v1/setup/orchestrator": { body: { url: null, workspace: null, token_stored: false } },
      },
      true,
    );
    expect(await screen.findByText("No kitchen yet")).toBeTruthy();
    expect(screen.getByText("fogon init")).toBeTruthy();
    expect(screen.getByText("The doctor runs once the kitchen is set up.")).toBeTruthy();
    expect(calls).not.toContain("/v1/kitchen");
    expect(calls).not.toContain("/v1/doctor");
  });

  it("shows the URL without credentials, the workspace and the token as presence only", async () => {
    mount({
      ...BASE,
      "/v1/setup/orchestrator": {
        body: { url: "https://u:secret@multica.example/api", workspace: "w", token_stored: true },
      },
    });
    expect(await screen.findByText("URL: https://multica.example/api")).toBeTruthy();
    expect(screen.getByText("Workspace: w")).toBeTruthy();
    expect(screen.getByText("Token stored: yes")).toBeTruthy();
    expect(screen.queryByText(/secret/)).toBeNull();
    expect(screen.queryByText("fogon login")).toBeNull();
    expect(document.querySelectorAll("input, textarea")).toHaveLength(0);
    expect(document.body.textContent?.match(/token/gi)).toHaveLength(1);
  });

  it("shows the login fix when no token is stored", async () => {
    mount({
      ...BASE,
      "/v1/setup/orchestrator": { body: { ...ORCH, token_stored: false } },
    });
    expect(await screen.findByText("Token stored: no")).toBeTruthy();
    expect(screen.getByText("fogon login")).toBeTruthy();
  });

  it("shows the kitchen summary outside setup mode", async () => {
    mount(BASE);
    expect(await screen.findByText(/1 projects · 2 agents · 3 runtimes/)).toBeTruthy();
    expect(screen.getByText("fogon")).toBeTruthy();
  });

  it("strips user info from URLs", () => {
    expect(displayUrl("http://a:b@h:1/")).toBe("http://h:1");
    expect(displayUrl("nonsense")).toBe("(unreadable)");
    expect(displayUrl(null)).toBe("");
  });
});

describe("the reads (AC27b)", () => {
  it("shows the code of a failed read and Try again refetches it", async () => {
    const user = userEvent.setup();
    let fail = true;
    const { calls } = mount({
      ...BASE,
      "/v1/setup/check": async () =>
        fail
          ? Response.json({ error: { code: "internal", message: "<b>boom</b>" } }, { status: 500 })
          : Response.json(CHECK),
    });
    expect(await screen.findByText("Could not read the stove: internal")).toBeTruthy();
    expect(screen.queryByText(/boom/)).toBeNull();
    fail = false;
    await user.click(screen.getByRole("button", { name: "Try again" }));
    expect(await screen.findByText("Codex")).toBeTruthy();
    expect(calls.filter((c) => c === "/v1/setup/check")).toHaveLength(2);
  });

  it("Check again refetches the stove and the orchestrator once each", async () => {
    const user = userEvent.setup();
    const { calls } = mount(BASE);
    await screen.findByText("Codex");
    await screen.findByText("Token stored: yes");
    await user.click(screen.getByRole("button", { name: "Check again" }));
    await waitFor(() => expect(calls.filter((c) => c === "/v1/setup/check")).toHaveLength(2));
    expect(calls.filter((c) => c === "/v1/setup/orchestrator")).toHaveLength(2);
  });
});

describe("the doctor (AC27)", () => {
  const REPORT = {
    healthy: false,
    checks: [
      { name: "connection", status: "passed", detail: "ok" },
      {
        name: "<img src=x onerror=alert(1)>",
        status: "failed",
        detail: "[x](javascript:alert(1))",
      },
    ],
    notes: ["<img src=x onerror=alert(1)>"],
  };

  it("never runs by itself, runs once per press, and shows text only", async () => {
    const user = userEvent.setup();
    let release: (response: Response) => void = () => {};
    const { calls, queryClient } = mount({
      ...BASE,
      "/v1/doctor": () => new Promise<Response>((resolve) => (release = resolve)),
    });
    const button = await screen.findByRole("button", { name: "Run doctor" });
    await queryClient.invalidateQueries();
    window.dispatchEvent(new Event("focus"));
    expect(calls).not.toContain("/v1/doctor");

    await user.click(button);
    const running = await screen.findByRole("button", { name: "Running…" });
    expect((running as HTMLButtonElement).disabled).toBe(true);
    await user.click(running);
    release(Response.json(REPORT));
    expect(await screen.findByText("Some checks failed")).toBeTruthy();
    expect(calls.filter((c) => c === "/v1/doctor")).toHaveLength(1);
    expect(screen.getAllByText("<img src=x onerror=alert(1)>")).toHaveLength(2);
    expect(screen.getByText("[x](javascript:alert(1))")).toBeTruthy();
    expect(document.querySelector("img, a")).toBeNull();
    expect(screen.getByText("failed")).toBeTruthy();
  });

  it("shows All checks passed for a healthy report", async () => {
    const user = userEvent.setup();
    mount({
      ...BASE,
      "/v1/doctor": { body: { healthy: true, checks: [], notes: [] } },
    });
    await user.click(await screen.findByRole("button", { name: "Run doctor" }));
    expect(await screen.findByText("All checks passed")).toBeTruthy();
  });

  it.each([
    [409, "setup_required", "The kitchen is not set up yet."],
    [502, "orchestrator_unavailable", "Multica did not answer. Try again in a moment."],
    [500, "internal", "The doctor could not run: internal"],
  ])("handles %i %s and re-enables the button", async (status, code, text) => {
    const user = userEvent.setup();
    const { calls } = mount({
      ...BASE,
      "/v1/doctor": { status, body: { error: { code, message: "untrusted" } } },
    });
    await user.click(await screen.findByRole("button", { name: "Run doctor" }));
    expect(await screen.findByText(text)).toBeTruthy();
    expect(screen.queryByText(/untrusted/)).toBeNull();
    const again = screen.getByRole("button", { name: "Run doctor" }) as HTMLButtonElement;
    expect(again.disabled).toBe(false);
    expect(calls.filter((c) => c === "/v1/doctor")).toHaveLength(1);
    if (code === "setup_required") {
      expect(within(screen.getByRole("status")).getByText("fogon init")).toBeTruthy();
    }
  });
});

const SOURCES = import.meta.glob(["./*.ts", "./*.tsx", "!./*.test.*"], {
  eager: true,
  query: "?raw",
  import: "default",
}) as Record<string, string>;

describe("design rules of the screen (AC27c)", () => {
  it("has no post, no raw HTML and no /v1/ path", () => {
    expect(Object.keys(SOURCES).length).toBeGreaterThan(3);
    for (const [file, source] of Object.entries(SOURCES)) {
      // The raw-HTML property name is built so this file itself does not trip the repo's raw-html rule.
      const rawHtml = ["dangerously", "SetInnerHTML"].join("");
      expect(source, file).not.toContain(rawHtml);
      expect(source, file).not.toMatch(/\.post\b|"\/v1\//);
    }
  });
});
