import { fireEvent, render, renderHook, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import {
  Burner,
  BurnerCard,
  OrderUp,
  PassLamp,
  Rail,
  RailTicket,
  roleInk,
  TerminalTail,
  TicketLog,
  TicketPaper,
  useArrivals,
} from "./index.ts";

describe("Rail and RailTicket", () => {
  it("hangs paper tickets in a named list: key, title, when, where", () => {
    render(
      <Rail label="The rail">
        <RailTicket issueKey="FOGO-4" title="Rate-limit" meta="fired 2d ago" footer="for fogon" />
        <RailTicket issueKey="FOGO-5" title="RSS" index={1} />
      </Rail>,
    );
    const items = within(screen.getByRole("list", { name: "The rail" })).getAllByRole("listitem");
    expect(items.map((li) => li.textContent)).toEqual([
      "FOGO-4fired 2d agoRate-limitfor fogon",
      "FOGO-5RSS",
    ]);
    // Without `onSelect` the paper is not a button.
    expect(screen.queryByRole("button")).toBeNull();
  });

  it("fades its far edge only while tickets hide past it", () => {
    render(
      <Rail label="The rail">
        <RailTicket issueKey="FOGO-4" title="Rate-limit" />
      </Rail>,
    );
    const list = screen.getByRole("list", { name: "The rail" });
    const size = (scrollWidth: number, clientWidth: number, scrollLeft: number) => {
      Object.defineProperty(list, "scrollWidth", { configurable: true, value: scrollWidth });
      Object.defineProperty(list, "clientWidth", { configurable: true, value: clientWidth });
      Object.defineProperty(list, "scrollLeft", { configurable: true, value: scrollLeft });
      fireEvent.scroll(list);
    };
    expect(list.getAttribute("data-more")).toBeNull();
    size(900, 400, 0);
    expect(list.getAttribute("data-more")).toBe("end");
    size(900, 400, 500);
    expect(list.getAttribute("data-more")).toBeNull();
  });

  it("tilts each ticket by its position, a fixed sequence", () => {
    render(
      <Rail label="The rail">
        <RailTicket issueKey="A-1" title="a" />
        <RailTicket issueKey="A-2" title="b" index={1} />
      </Rail>,
    );
    const papers = [...document.querySelectorAll<HTMLElement>("[data-rail-ticket] > div")];
    expect(papers.map((p) => p.style.getPropertyValue("--fogon-ticket-tilt"))).toEqual([
      "-1.2deg",
      "0.8deg",
    ]);
  });

  it("is a button when it opens something, marked current when its detail is open", async () => {
    const onSelect = vi.fn();
    render(
      <Rail label="The rail">
        <RailTicket issueKey="FOGO-4" title="x" onSelect={onSelect} selected data-issue-row="r" />
      </Rail>,
    );
    const button = screen.getByRole("button", { name: /FOGO-4/ });
    expect(button.getAttribute("aria-current")).toBe("true");
    expect(button.getAttribute("data-issue-row")).toBe("r");
    await userEvent.click(button);
    expect(onSelect).toHaveBeenCalledOnce();
  });

  it("drops a ticket that arrives after the first render, and only that one", () => {
    const { rerender } = render(
      <Rail label="The rail">
        <RailTicket issueKey="A-1" title="a" />
      </Rail>,
    );
    expect(document.querySelector(".fogon-hang")).toBeNull();
    rerender(
      <Rail label="The rail">
        <RailTicket issueKey="A-1" title="a" />
        <RailTicket issueKey="A-2" title="b" arriving />
      </Rail>,
    );
    // Fired onto the rail, it drops onto its clip and swings into its tilt.
    const risen = [...document.querySelectorAll(".fogon-hang")].map((li) => li.textContent);
    expect(risen).toEqual(["A-2b"]);
  });
});

describe("useArrivals", () => {
  it("knows nothing has arrived on the first data, then names what is new", () => {
    const { result, rerender } = renderHook(({ ids }) => useArrivals(ids), {
      initialProps: { ids: undefined as string[] | undefined },
    });
    expect([...result.current]).toEqual([]);
    rerender({ ids: ["a", "b"] });
    expect([...result.current]).toEqual([]);
    rerender({ ids: ["a", "b", "c"] });
    expect([...result.current]).toEqual(["c"]);
  });
});

describe("BurnerCard", () => {
  const card = (state: "cooking" | "waiting" | "idle" | undefined) => (
    <ul>
      <BurnerCard station="developer" name="Developer" state={state} issue="FOGO-2 Hero" />
    </ul>
  );

  it("lights every petal in the role's colour while cooking, three in Core while waiting, none otherwise", () => {
    const lit = (state: "cooking" | "waiting" | "idle" | undefined) => {
      const { container, unmount } = render(card(state));
      const burner = container.querySelector<HTMLElement>("[data-burner]");
      const petals = [...container.querySelectorAll("[data-petal]")];
      const result = {
        state: burner?.dataset.burnerState,
        lit: burner?.dataset.lit,
        petals: petals.filter((p) => p.getAttribute("data-petal") === "lit").length,
        core: petals.filter((p) => p.getAttribute("class")?.includes("fill-fire-core")).length,
        flicker: container.querySelectorAll(".fogon-petal-lit").length,
      };
      unmount();
      return result;
    };
    expect(lit("cooking")).toEqual({ state: "cooking", lit: "8", petals: 8, core: 0, flicker: 8 });
    expect(lit("waiting")).toEqual({ state: "waiting", lit: "3", petals: 3, core: 3, flicker: 0 });
    expect(lit("idle")).toEqual({ state: "idle", lit: "0", petals: 0, core: 0, flicker: 0 });
    expect(lit(undefined)).toEqual({ state: "resting", lit: "0", petals: 0, core: 0, flicker: 0 });
  });

  it("says the state in words on top, the name in the role's colour, the issue and the time", () => {
    render(
      <ul>
        <BurnerCard
          station="qa"
          name="QA"
          state="cooking"
          statusLabel="Cooking"
          issue="FOGO-7 Safari"
          time="lit 12m ago"
        />
      </ul>,
    );
    const item = screen.getByRole("listitem");
    // (Without the brand's characters the avatar draws the initials, "Q".)
    expect(item.textContent).toBe("CookingQQAFOGO-7 Safarilit 12m ago");
    expect(within(item).getByText("QA").className).toContain("text-role-qa");
  });

  it("is one button over the whole card when it opens the issue", async () => {
    const onSelect = vi.fn();
    render(
      <ul>
        <BurnerCard
          station="developer"
          name="Developer"
          state="cooking"
          issue="FOGO-2 Hero"
          onSelect={onSelect}
          selected
          buttonProps={{ "data-issue-row": "burners:FOGO-2" }}
        />
      </ul>,
    );
    const button = screen.getByRole("button", { name: "FOGO-2 Hero" });
    expect(button.getAttribute("aria-current")).toBe("true");
    expect(button.getAttribute("data-issue-row")).toBe("burners:FOGO-2");
    expect(screen.getByRole("listitem").getAttribute("data-selected")).toBe("true");
    await userEvent.click(button);
    expect(onSelect).toHaveBeenCalledOnce();
  });
});

describe("roleInk", () => {
  it("is the role's ink, the CI gate's by its name, neutral for a role it does not know", () => {
    expect(roleInk("developer")).toBe("text-role-developer");
    expect(roleInk("devops", "ci-gate")).toBe("text-role-ci-gate");
    expect(roleInk("sommelier")).toBe("text-ink-muted");
  });
});

describe("a ticket's journey", () => {
  it("lands the ticket's key on the burner it was taken to, and the petals catch, only when told", () => {
    const card = (landing?: string) => (
      <ul>
        <BurnerCard
          station="developer"
          name="Developer"
          state="cooking"
          issue="FOGO-4 Rate-limit"
          landing={landing}
        />
      </ul>
    );
    const { container, rerender } = render(card());
    expect(container.querySelector("[data-landing]")).toBeNull();
    expect(container.querySelector(".fogon-land")).toBeNull();
    rerender(card("FOGO-4"));
    const li = container.querySelector<HTMLElement>("[data-burner-card]");
    expect(li?.dataset.landing).toBe("FOGO-4");
    const scrap = li?.querySelector<HTMLElement>(".fogon-land");
    // A scrap of paper with the key, decorative: the card already says what is on the burner.
    expect(scrap?.textContent).toBe("FOGO-4");
    expect(scrap?.getAttribute("aria-hidden")).toBe("true");
    expect(scrap?.className).toContain("bg-surface-paper");
  });

  it("raises an order that comes up under the lamp from further down than a plain arrival", () => {
    const { container, rerender } = render(<OrderUp title="Order up!" issue="FOGO-1" />);
    expect(container.querySelector(".fogon-rise-up")).toBeNull();
    rerender(<OrderUp title="Order up!" issue="FOGO-1" arriving />);
    expect(container.querySelector("[data-order-up]")?.className).toContain("fogon-rise-up");
  });
});

describe("PassLamp and OrderUp", () => {
  it("lights the lamp and its glow only when something is at the pass", () => {
    const { container, rerender } = render(<PassLamp lit />);
    const lamp = container.querySelector<HTMLElement>("[data-pass-lamp]");
    expect(lamp?.dataset.lit).toBe("true");
    expect(lamp?.getAttribute("aria-hidden")).toBe("true");
    expect(container.querySelector(".fogon-lamp-glow")).not.toBeNull();
    rerender(<PassLamp lit={false} />);
    expect(container.querySelector(".fogon-lamp-glow")).toBeNull();
  });

  it("throws the lit lamp's beam down to the pass, and the pool it leaves on the order under it", () => {
    const { container, rerender } = render(<PassLamp lit />);
    expect(container.querySelector("[data-lamp-beam]")).not.toBeNull();
    rerender(<PassLamp lit={false} />);
    expect(container.querySelector("[data-lamp-beam]")).toBeNull();

    rerender(<OrderUp title="Order up!" issue="FOGO-1" lit />);
    const card = container.querySelector<HTMLElement>("[data-order-up]");
    expect(card?.dataset.lit).toBe("true");
    // The light that landed is a layer of the card itself, still: only the beam above it breathes.
    expect(card?.className).toContain("bg-(image:--fogon-glow-pool)");
    expect(card?.className).not.toContain("fogon-lamp-glow");
    rerender(<OrderUp title="Order up!" issue="FOGO-8" />);
    expect(container.querySelector("[data-order-up]")?.className).not.toContain("glow-pool");
  });

  it("calls the order with its bell, the issue, a line about it and its action", async () => {
    const onSelect = vi.fn();
    render(
      <OrderUp
        title="Order up!"
        issue="FOGO-1 Waitlist"
        ringing
        onSelect={onSelect}
        action={<span>Taste it</span>}
      >
        2 PRs ready to taste
      </OrderUp>,
    );
    expect(screen.getByRole("heading", { name: "Order up!" })).toBeTruthy();
    expect(document.querySelector("[data-ringing]")?.getAttribute("data-ringing")).toBe("true");
    expect(document.querySelector(".fogon-bell-ring")).not.toBeNull();
    expect(screen.getByText("2 PRs ready to taste")).toBeTruthy();
    await userEvent.click(screen.getByRole("button", { name: "FOGO-1 Waitlist" }));
    expect(onSelect).toHaveBeenCalledOnce();
  });

  it("keeps a waiting order's bell still", () => {
    render(<OrderUp title="Order up!" issue="FOGO-2" />);
    expect(document.querySelector(".fogon-bell-ring")).toBeNull();
    expect(screen.queryByRole("button")).toBeNull();
  });
});

describe("TerminalTail", () => {
  const lines = [
    { id: 1, text: "Read index.astro" },
    { id: 2, text: "Edit Hero.astro", failed: true },
  ];

  it("prints the last actions after a prompt, in a named list", () => {
    render(<TerminalTail label="Last actions of developer" lines={lines} />);
    const list = screen.getByRole("list", { name: "Last actions of developer" });
    const items = within(list).getAllByRole("listitem");
    expect(items.map((li) => li.textContent)).toEqual(["›Read index.astro", "›Edit Hero.astro"]);
    // A failed action's marker takes the failure colour.
    expect(items[1]?.firstElementChild?.className).toContain("text-status-failed");
    expect(list.querySelector("[data-cursor]")).toBeNull();
  });

  it("numbers the lines of a log and blinks a cursor after the last while the station cooks", () => {
    render(<TerminalTail label="Log" lines={lines} numbered live />);
    const items = screen.getAllByRole("listitem");
    expect(items.map((li) => li.textContent)).toEqual(["01Read index.astro", "02Edit Hero.astro"]);
    expect(items[1]?.querySelector("[data-cursor]")).not.toBeNull();
    expect(items[0]?.querySelector("[data-cursor]")).toBeNull();
  });

  it("prints a line's time at its end when the log is given one (a station's page)", () => {
    render(
      <TerminalTail
        label="Log"
        numbered
        lines={[
          { id: 1, text: "Read index.astro", meta: "10:42" },
          { id: 2, text: "Grep" },
        ]}
      />,
    );
    const [first, second] = screen.getAllByRole("listitem");
    expect(first?.textContent).toBe("01Read index.astro10:42");
    expect(within(first as HTMLElement).getByText("10:42").className).toContain("text-ink-faint");
    expect(second?.textContent).toBe("02Grep");
  });

  it("raises only the lines that arrive after it first showed", () => {
    const { rerender } = render(<TerminalTail label="Log" lines={lines} />);
    expect(document.querySelector(".fogon-rise")).toBeNull();
    rerender(<TerminalTail label="Log" lines={[...lines, { id: 3, text: "Bash pnpm test" }]} />);
    expect([...document.querySelectorAll(".fogon-rise")].map((li) => li.textContent)).toEqual([
      "›Bash pnpm test",
    ]);
  });
});

describe("TicketPaper", () => {
  it("prints the ticket taken off the rail: key, title, age and where it goes, on paper with its clip", () => {
    render(
      <TicketPaper
        issueKey="FOGO-2"
        title="Landing page hero"
        meta="lit 40m ago"
        footer="for fogondev/fogon"
      />,
    );
    const paper = document.querySelector("[data-ticket-paper]") as HTMLElement;
    expect(paper.textContent).toBe("FOGO-2lit 40m agoLanding page herofor fogondev/fogon");
    expect(paper.querySelector(".bg-surface-paper")).not.toBeNull();
    expect(screen.getByText("Landing page hero").className).toContain("text-title");
  });

  it("hides the key and the title from screen readers when a heading already says them", () => {
    render(
      <TicketPaper issueKey="FOGO-2" title="Landing page hero" meta="fired 10:42" titleHidden />,
    );
    expect(screen.getByText("FOGO-2").getAttribute("aria-hidden")).toBe("true");
    expect(screen.getByText("Landing page hero").getAttribute("aria-hidden")).toBe("true");
    expect(screen.getByText("fired 10:42").closest("[aria-hidden]")).toBeNull();
  });
});

describe("TicketLog", () => {
  it("lists each station's turn with its character wearing how it went, newest first as given", () => {
    render(
      <TicketLog
        label="Runs"
        entries={[
          { id: "b", station: "qa", name: "QA", status: "cooking", at: "now", detail: "2m" },
          {
            id: "a",
            station: "developer",
            name: "Developer",
            status: "done",
            at: "1h ago",
            detail: "5m · 1.2k tokens",
          },
        ]}
      />,
    );
    const list = screen.getByRole("list", { name: "Runs" });
    const [first, second] = within(list).getAllByRole("listitem");
    // Without the brand's characters (no provider here) the tile shows initials: read the words beside it.
    expect(first?.lastElementChild?.textContent).toBe("QAnowCooking2m");
    expect(second?.lastElementChild?.textContent).toBe("Developer1h agoDone5m · 1.2k tokens");
    expect(within(first as HTMLElement).getByText("QA").className).toContain("text-role-qa");
    // The character tile of each station, decorative beside its name.
    expect(first?.querySelector('[data-station="qa"]')?.getAttribute("aria-hidden")).toBe("true");
    // A hairline joins a turn to the next one; the last has none.
    expect(first?.querySelector("span.w-px")).not.toBeNull();
    expect(second?.querySelector("span.w-px")).toBeNull();
  });
});

describe("Burner", () => {
  it("draws the stove on its own, lit by the state, outside a burner card", () => {
    render(<Burner station="developer" state="cooking" />);
    const stove = document.querySelector("[data-burner]") as HTMLElement;
    expect(stove.getAttribute("data-lit")).toBe("8");
    expect(stove.getAttribute("aria-hidden")).toBe("true");
  });

  it("grows with its card in two steps: 30 % from 16 rem inside, 60 % from 24 rem (an ultrawide's row)", () => {
    render(<Burner station="developer" state="cooking" />);
    const stove = document.querySelector("[data-burner]") as HTMLElement;
    expect(stove.className).toContain("@min-[16rem]:[zoom:1.3]");
    expect(stove.className).toContain("@min-[24rem]:[zoom:1.6]");
  });
});
