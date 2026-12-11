import { render, screen, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import {
  DaySeparator,
  dayLabel,
  HOVER_GROUP,
  HoverTime,
  IssueLink,
  Kbd,
  PathText,
  Step,
  Steps,
  stationStateLabel,
  Timeline,
} from "./index.ts";

describe("dayLabel", () => {
  const now = "2026-12-10T17:00:00Z";
  it("says Today, Yesterday, or the date, in the given zone", () => {
    expect(dayLabel("2026-12-10T08:00:00Z", { now, timeZone: "UTC" })).toBe("Today");
    expect(dayLabel("2026-12-09T23:30:00Z", { now, timeZone: "UTC" })).toBe("Yesterday");
    expect(dayLabel("2026-12-08T10:00:00Z", { now, timeZone: "UTC" })).toBe("Dec 8");
    expect(dayLabel("2025-12-08T10:00:00Z", { now, timeZone: "UTC" })).toBe("Dec 8, 2025");
    // In Tokyo it is already Dec 11: the morning of Dec 10 (UTC) was yesterday there.
    expect(dayLabel("2026-12-10T08:00:00Z", { now, timeZone: "Asia/Tokyo" })).toBe("Yesterday");
    expect(dayLabel("not a date", { now })).toBeNull();
  });
});

describe("DaySeparator", () => {
  it("is a separator named by its day, a list item inside a thread's list", () => {
    render(
      <ol>
        <DaySeparator label="Yesterday" as="li" />
      </ol>,
    );
    const separator = screen.getByRole("separator", { name: "Yesterday" });
    expect(separator.tagName).toBe("LI");
    expect(separator.textContent).toBe("Yesterday");
  });

  it("is a plain separator outside a list", () => {
    render(<DaySeparator label="Today" />);
    expect(screen.getByRole("separator", { name: "Today" }).tagName).toBe("DIV");
  });
});

describe("HoverTime", () => {
  it("is the time, hidden until the pointer or the focus is in its group", () => {
    render(
      <div className={HOVER_GROUP}>
        <HoverTime at="2026-12-10T17:05:00Z" timeZone="UTC" />
      </div>,
    );
    const time = screen.getByText("5:05 PM");
    expect(time.tagName).toBe("TIME");
    expect(time.className).toContain("opacity-0");
    expect(time.className).toContain("group-hover/hover:opacity-100");
    expect(time.className).toContain("group-focus-within/hover:opacity-100");
    expect(HOVER_GROUP).toBe("group/hover");
  });
});

describe("PathText", () => {
  it("is a path in mono that keeps its file name in view when it is cut", () => {
    render(<PathText path="site/src/components/Hero.astro" />);
    const code = screen.getByText("site/src/components/Hero.astro");
    expect(code.tagName).toBe("CODE");
    expect(code.className).toContain("font-mono");
    expect(code.getAttribute("dir")).toBe("ltr");
    const box = code.parentElement as HTMLElement;
    expect(box.getAttribute("dir")).toBe("rtl");
    expect(box.className).toContain("truncate");
  });
});

describe("Timeline objects", () => {
  it("draws a command and a path as code", () => {
    render(
      <Timeline
        timeZone="UTC"
        items={[
          { id: "1", at: "2026-12-10T17:01:00Z", text: "Ran", object: "pnpm test" },
          {
            id: "2",
            at: "2026-12-10T17:02:00Z",
            text: "Edited",
            object: "site/index.ts",
            objectKind: "path",
          },
        ]}
      />,
    );
    expect(screen.getByText("pnpm test").tagName).toBe("CODE");
    expect(screen.getByText("site/index.ts").tagName).toBe("CODE");
  });
});

describe("IssueLink without a title", () => {
  it("still shows that it is a link on hover: the key underlines", () => {
    render(<IssueLink issueKey="FOGO-3" href="/pass/FOGO-3" />);
    const key = within(screen.getByRole("link", { name: "FOGO-3" })).getByText("FOGO-3");
    expect(key.className).toContain("group-hover/issue:underline");
  });

  it("does not underline the key when the title is there to carry the cue", () => {
    render(<IssueLink issueKey="FOGO-3" title="Deploy" href="/pass/FOGO-3" />);
    expect(screen.getByText("FOGO-3").className).not.toContain("underline");
  });
});

describe("Kbd keys", () => {
  it("draws each key cap in the UI font, not the browser's monospace", () => {
    const { container } = render(<Kbd keys={["Shift", "Enter"]} />);
    for (const key of container.querySelectorAll("kbd kbd")) {
      expect(key.className).toContain("font-sans");
    }
  });
});

describe("Steps", () => {
  it("is an ordered list of steps, each with its lead and what to do", () => {
    render(
      <Steps label="Set up the kitchen">
        <Step title="In a terminal, set up the kitchen:">
          <code>fogon init</code>
        </Step>
        <Step title="Then restart fogond." />
      </Steps>,
    );
    const list = screen.getByRole("list", { name: "Set up the kitchen" });
    expect(list.tagName).toBe("OL");
    const steps = within(list).getAllByRole("listitem");
    expect(steps).toHaveLength(2);
    expect(within(steps[0] as HTMLElement).getByText("fogon init")).toBeTruthy();
    expect(within(steps[1] as HTMLElement).getByText("Then restart fogond.")).toBeTruthy();
  });
});

describe("stationStateLabel", () => {
  it("says the finer words of a resting station, and the vocabulary's for the rest", () => {
    expect(stationStateLabel("listening")).toBe("Listening");
    expect(stationStateLabel("handed_off")).toBe("Handed off");
    expect(stationStateLabel("cooking")).toBe("Cooking");
    expect(stationStateLabel("waiting_on_you")).toBe("Waiting on you");
    expect(stationStateLabel("idle")).toBe("Idle");
  });
});
