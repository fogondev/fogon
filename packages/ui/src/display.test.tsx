import { STATUS_KEYS, STATUSES } from "@fogon/ui-tokens/status";
import { render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { IssueLink, Kbd, Monogram, StationAvatar, StatusBadge, StatusDot } from "./index.ts";

describe("StatusBadge", () => {
  it("shows the vocabulary's label for every status, with its dot", () => {
    for (const status of STATUS_KEYS) {
      const { container, unmount } = render(<StatusBadge status={status} />);
      const badge = container.firstElementChild as HTMLElement;
      expect(badge.textContent).toBe(STATUSES[status].label);
      expect(badge.dataset.status).toBe(status);
      expect(badge.querySelector("[data-status-dot]")).not.toBeNull();
      unmount();
    }
  });

  it("only animates what is cooking", () => {
    for (const status of STATUS_KEYS) {
      const { container, unmount } = render(<StatusBadge status={status} />);
      const dot = container.querySelector("[data-status-dot]") as HTMLElement;
      expect(dot.dataset.live === "true", status).toBe(status === "cooking");
      unmount();
    }
  });

  it("takes a more precise label but keeps the state's color", () => {
    render(<StatusBadge status="cooking" label="In development" />);
    const badge = screen.getByText("In development").closest("[data-status]") as HTMLElement;
    expect(badge.dataset.status).toBe("cooking");
  });

  it("does not draw its label in the status color, so it reads in both themes", () => {
    const { container } = render(<StatusBadge status="waiting" />);
    const badge = container.firstElementChild as HTMLElement;
    expect(badge.className).toContain("text-ink-foreground");
    expect(badge.className).not.toContain("text-status-waiting");
  });
});

describe("StatusDot", () => {
  it("is an image named by its status, unless it is decorative", () => {
    render(
      <>
        <StatusDot status="blocked" />
        <StatusDot status="done" label="Merged" />
        <StatusDot status="failed" decorative />
      </>,
    );
    expect(screen.getByRole("img", { name: "Blocked" })).toBeTruthy();
    expect(screen.getByRole("img", { name: "Merged" })).toBeTruthy();
    expect(screen.queryByRole("img", { name: "Failed" })).toBeNull();
  });

  it("tells idle and blocked apart by shape, not only by color", () => {
    render(
      <>
        <StatusDot status="idle" />
        <StatusDot status="blocked" />
        <StatusDot status="waiting" />
      </>,
    );
    expect(screen.getByRole("img", { name: "Idle" }).className).toContain("bg-transparent");
    expect(screen.getByRole("img", { name: "Blocked" }).className).not.toContain("rounded-full");
    expect(screen.getByRole("img", { name: "Waiting on you" }).className).toContain("rounded-full");
  });

  it("has a ring and can stop pulsing", () => {
    render(<StatusDot status="cooking" pulse={false} />);
    const dot = screen.getByRole("img", { name: "Cooking" });
    expect(dot.className).toContain("ring-2");
    expect(dot.dataset.live).toBe("false");
  });
});

describe("StationAvatar", () => {
  it("wears the station's role color and icon", () => {
    const { container } = render(<StationAvatar station="developer" />);
    const avatar = container.firstElementChild as HTMLElement;
    expect(avatar.className).toContain("text-role-developer");
    expect(avatar.querySelector("svg")).not.toBeNull();
    expect(avatar.getAttribute("aria-hidden")).toBe("true");
  });

  it("shows initials when asked, and a neutral color for a station outside the five", () => {
    const { container } = render(<StationAvatar station="release-manager" variant="initials" />);
    const avatar = container.firstElementChild as HTMLElement;
    expect(avatar.textContent).toBe("RM");
    const { container: chief } = render(
      <StationAvatar station="chief-of-staff" variant="initials" />,
    );
    expect(chief.firstElementChild?.textContent).toBe("CS");
    expect(avatar.className).not.toContain("role-");
  });

  it("never shrinks, and its smallest size is 20 px", () => {
    const { container } = render(<StationAvatar station="ciso" size="xs" />);
    const avatar = container.firstElementChild as HTMLElement;
    expect(avatar.className).toContain("shrink-0");
    expect(avatar.className).toContain("size-5");
  });

  it("draws its gear large enough to read: 18 px in the 32 px row size, never below 12 px", () => {
    const glyph = (size: "xs" | "sm" | "default" | "lg" | "xl") => {
      const { container, unmount } = render(<StationAvatar station="developer" size={size} />);
      const avatar = container.firstElementChild as HTMLElement;
      const result = {
        box: avatar.className,
        icon: avatar.querySelector("svg")?.getAttribute("width"),
      };
      unmount();
      return result;
    };
    expect(glyph("lg").box).toContain("size-8");
    expect(glyph("lg").icon).toBe("18");
    expect(glyph("xl").icon).toBe("22");
    expect(glyph("default").icon).toBe("16");
    expect(glyph("sm").icon).toBe("14");
    expect(glyph("xs").icon).toBe("12");
  });

  it("is a named image when it stands alone, with an optional status dot", () => {
    render(<StationAvatar station="architect" label="Architect" status="cooking" />);
    const avatar = screen.getByRole("img", { name: "Architect" });
    expect(avatar.querySelector("[data-status-dot]")).not.toBeNull();
  });
});

describe("Monogram", () => {
  it("shows the project's initial, filled when it is the active project", () => {
    const { container, rerender } = render(<Monogram name="fogon.dev" />);
    const mark = container.firstElementChild as HTMLElement;
    expect(mark.textContent).toBe("F");
    expect(mark.getAttribute("aria-hidden")).toBe("true");
    expect(mark.className).not.toContain("bg-primary");
    // Projects are rounded squares; stations are the circles.
    expect(mark.className).toContain("rounded-[30%]");
    rerender(<Monogram name="fogon.dev" active />);
    expect((container.firstElementChild as HTMLElement).className).toContain("bg-primary");
  });
});

describe("IssueLink", () => {
  it("links the key and the title to the issue", () => {
    render(<IssueLink issueKey="FOGO-2" title="Landing page hero" href="/service?issue=FOGO-2" />);
    const link = screen.getByRole("link", { name: "FOGO-2 Landing page hero" });
    expect(link.getAttribute("href")).toBe("/service?issue=FOGO-2");
  });

  it("truncates a long title and keeps the key whole", () => {
    render(<IssueLink issueKey="FOGO-2" title="A very long title" />);
    expect(screen.getByText("A very long title").className).toContain("truncate");
    expect(screen.getByText("FOGO-2").className).toContain("shrink-0");
    expect(screen.queryByRole("link")).toBeNull();
  });

  it("draws the key with proportional figures, so its hyphen stays tight", () => {
    render(<IssueLink issueKey="FOGO-1" title="Hero" />);
    // Inter's tabular figures widen the hyphen: the key read `FOGO - 1` on every screen.
    expect(screen.getByText("FOGO-1").className).not.toContain("tabular-nums");
    // Reset, since a tabular row or cell around it would pass its figures down.
    expect(screen.getByText("FOGO-1").className).toContain("normal-nums");
  });

  it("draws the link with the app's router when given one", () => {
    render(
      <IssueLink
        issueKey="FOGO-3"
        href="/pass/FOGO-3"
        renderLink={({ href, className, children }) => (
          <a href={`#${href}`} className={className} data-router>
            {children}
          </a>
        )}
      />,
    );
    const link = screen.getByRole("link", { name: "FOGO-3" });
    expect(link.getAttribute("href")).toBe("#/pass/FOGO-3");
    expect(link.dataset.router).toBeDefined();
  });
});

describe("Kbd", () => {
  it("draws each key of a shortcut as its own key", () => {
    const { container } = render(<Kbd keys={["⌘", "K"]} />);
    const keys = container.querySelectorAll("kbd kbd");
    expect([...keys].map((key) => key.textContent)).toEqual(["⌘", "K"]);
  });
});
