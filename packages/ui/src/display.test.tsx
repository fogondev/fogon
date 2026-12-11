import { STATUS_KEYS, STATUSES } from "@fogon/ui-tokens/status";
import { render, screen } from "@testing-library/react";
import type { ReactNode } from "react";
import { describe, expect, it } from "vitest";
import {
  AVATAR_SIZES,
  IssueLink,
  Kbd,
  Monogram,
  StationAvatar,
  type StationCharacterProps,
  StationCharacterProvider,
  StatusBadge,
  StatusDot,
} from "./index.ts";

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

/** A stand-in for `RoleCharacter` (ui cannot import the brand): it shows what the avatar passed it. */
function FakeCharacter(props: StationCharacterProps) {
  return (
    <svg
      aria-hidden={props.decorative}
      data-character=""
      data-station={props.station}
      data-agent={props.agent ?? ""}
      data-state={props.state ?? "resting"}
      data-motion={props.motion ?? ""}
      width={props.size}
      height={props.size}
    />
  );
}

function withCharacters(node: ReactNode) {
  return render(
    <StationCharacterProvider character={FakeCharacter}>{node}</StationCharacterProvider>,
  );
}

describe("StationAvatar", () => {
  it("draws the station's character in a tile of its role colour", () => {
    const { container } = withCharacters(<StationAvatar station="developer" />);
    const avatar = container.firstElementChild as HTMLElement;
    expect(avatar.className).toContain("bg-role-developer/10");
    expect(avatar.className).toContain("ring-role-developer/28");
    const character = avatar.querySelector("svg[data-character]");
    expect(character?.getAttribute("data-station")).toBe("developer");
    // Decorative next to the name it sits beside: the tile and the character are both hidden.
    expect(avatar.getAttribute("aria-hidden")).toBe("true");
    expect(character?.getAttribute("aria-hidden")).toBe("true");
  });

  it("gives QA and the CI gate their own colour; the gate is found by its agent name", () => {
    const qa = withCharacters(<StationAvatar station="qa" />).container
      .firstElementChild as HTMLElement;
    expect(qa.className).toContain("bg-role-qa/10");
    const gate = withCharacters(<StationAvatar station="devops" agent="ci-gate" />).container
      .firstElementChild as HTMLElement;
    expect(gate.className).toContain("bg-role-ci-gate/10");
    expect(gate.querySelector("svg")?.getAttribute("data-agent")).toBe("ci-gate");
  });

  it("passes the state and the motion budget to the character, and no state when it rests", () => {
    const cooking = withCharacters(
      <StationAvatar station="developer" state="cooking" motion="still" />,
    ).container;
    expect(cooking.querySelector("svg")?.getAttribute("data-state")).toBe("cooking");
    expect(cooking.querySelector("svg")?.getAttribute("data-motion")).toBe("still");
    const resting = withCharacters(<StationAvatar station="developer" />).container;
    expect(resting.querySelector("svg")?.getAttribute("data-state")).toBe("resting");
  });

  it("draws a neutral mark, not a character, for a run no station took (SV-8)", () => {
    for (const station of ["unmapped", ""]) {
      const { container, unmount } = withCharacters(
        <StationAvatar station={station} state="cooking" size="lg" />,
      );
      const avatar = container.firstElementChild as HTMLElement;
      expect(avatar.querySelector("svg[data-character]")).toBeNull();
      expect(avatar.hasAttribute("data-unattributed")).toBe(true);
      expect(avatar.className).toContain("border-dashed");
      expect(avatar.className).not.toContain("bg-role-");
      expect(avatar.textContent).toBe("");
      unmount();
    }
  });

  it("shows the initials without a character slot, or when asked", () => {
    const plain = render(<StationAvatar station="developer" />).container;
    expect(plain.textContent).toBe("D");
    expect(plain.querySelector("svg")).toBeNull();
    const { container } = withCharacters(
      <StationAvatar station="release-manager" variant="initials" />,
    );
    const avatar = container.firstElementChild as HTMLElement;
    expect(avatar.textContent).toBe("RM");
    const { container: chief } = withCharacters(
      <StationAvatar station="chief-of-staff" variant="initials" />,
    );
    expect(chief.firstElementChild?.textContent).toBe("CS");
  });

  it("is neutral for a station outside the brigade", () => {
    const unknown = withCharacters(<StationAvatar station="release-manager" />).container;
    const avatar = unknown.firstElementChild as HTMLElement;
    expect(avatar.className).not.toContain("role-");
    expect(avatar.className).toContain("bg-surface-raised");
  });

  it("bare draws the character without its tile", () => {
    const { container } = withCharacters(<StationAvatar station="qa" size="hero" variant="bare" />);
    const avatar = container.firstElementChild as HTMLElement;
    expect(avatar.className).not.toContain("bg-role-qa");
    expect(avatar.className).not.toContain("ring-1");
    expect(avatar.querySelector("svg")?.getAttribute("width")).toBe("104");
  });

  it("never shrinks, and its smallest size is 20 px", () => {
    const { container } = withCharacters(<StationAvatar station="developer" size="xs" />);
    const avatar = container.firstElementChild as HTMLElement;
    expect(avatar.className).toContain("shrink-0");
    expect(avatar.className).toContain("size-5");
  });

  it("has seven sizes, from 20 px to the 104 px profile tile, and the character fills the tile", () => {
    expect(AVATAR_SIZES).toEqual(["xs", "sm", "default", "lg", "xl", "2xl", "hero"]);
    const sizes: Record<string, string> = {
      xs: "20",
      sm: "24",
      default: "28",
      lg: "32",
      xl: "40",
      "2xl": "56",
      hero: "104",
    };
    for (const size of AVATAR_SIZES) {
      const { container, unmount } = withCharacters(
        <StationAvatar station="developer" size={size} />,
      );
      expect(container.querySelector("svg")?.getAttribute("width")).toBe(sizes[size]);
      unmount();
    }
  });

  it("rounds its tile like Andrew's profile tile: about 0.28 of its size", () => {
    const tile = (size: "lg" | "hero") =>
      (
        withCharacters(<StationAvatar station="qa" size={size} />).container
          .firstElementChild as HTMLElement
      ).className;
    expect(tile("lg")).toContain("rounded-[9px]");
    expect(tile("hero")).toContain("rounded-[29px]");
  });

  it("is a named image when it stands alone, with an optional status dot", () => {
    withCharacters(<StationAvatar station="architect" label="Architect" status="cooking" />);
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
