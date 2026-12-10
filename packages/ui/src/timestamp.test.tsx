import { act, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { Timestamp } from "./index.ts";

afterEach(() => {
  vi.useRealTimers();
});

describe("Timestamp", () => {
  const at = "2026-12-10T17:15:50Z";

  it("is a <time> with the machine instant, the relative text and the full date in its title", () => {
    render(<Timestamp at={at} now="2026-12-10T17:20:50Z" timeZone="UTC" />);
    const time = screen.getByText("5m ago");
    expect(time.tagName).toBe("TIME");
    expect(time.getAttribute("datetime")).toBe("2026-12-10T17:15:50.000Z");
    expect(time.getAttribute("title")).toBe("Dec 10, 2026, 5:15 PM");
    expect(time.className).toContain("tabular-nums");
  });

  it("updates itself as time passes", () => {
    vi.useFakeTimers({ toFake: ["Date", "setInterval", "clearInterval"] });
    vi.setSystemTime(new Date("2026-12-10T17:16:00Z"));
    render(<Timestamp at={at} timeZone="UTC" />);
    expect(screen.getByText("just now")).toBeTruthy();
    act(() => {
      vi.advanceTimersByTime(3 * 60_000);
    });
    expect(screen.getByText("3m ago")).toBeTruthy();
    act(() => {
      vi.advanceTimersByTime(2 * 3_600_000);
    });
    expect(screen.getByText("2h ago")).toBeTruthy();
  });

  it("shows the clock time or the day when asked", () => {
    render(
      <>
        <Timestamp at={at} format="time" timeZone="UTC" />
        <Timestamp at={at} format="date" now="2026-12-11T00:00:00Z" timeZone="UTC" />
        <Timestamp at={at} format="datetime" timeZone="UTC" />
      </>,
    );
    expect(screen.getByText("5:15 PM").tagName).toBe("TIME");
    expect(screen.getByText("Dec 10").tagName).toBe("TIME");
    expect(screen.getByText("Dec 10, 2026, 5:15 PM").tagName).toBe("TIME");
  });

  it("renders nothing for a time it cannot read", () => {
    const { container } = render(<Timestamp at="soon" />);
    expect(container.childNodes).toHaveLength(0);
  });
});
