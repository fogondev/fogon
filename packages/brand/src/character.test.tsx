import { STATUS_KEYS, type StatusKey } from "@fogon/ui-tokens/status";
import { act, render } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import tokens from "../../../design/tokens.json";
import light from "../../ui-tokens/src/light.json";
import {
  CHARACTER_PERSPECTIVES,
  characterDetail,
  characterLabel,
  characterPerspective,
  PERSPECTIVE_LOOKS,
  PerspectiveCharacter,
} from "./index.ts";

// Vite's CSS plugin empties a `.css?raw` import under vitest, so the stylesheet is read through a glob of its text.
const css = Object.values(
  import.meta.glob<string>("./brand.css", { query: "?raw", import: "default", eager: true }),
).join("");

afterEach(() => vi.unstubAllGlobals());

function reduceMotion(reduced: boolean) {
  vi.stubGlobal("matchMedia", (query: string) => ({
    matches: reduced && query.includes("prefers-reduced-motion"),
    media: query,
    addEventListener: () => {},
    removeEventListener: () => {},
  }));
}

function svgOf(container: HTMLElement): SVGSVGElement {
  const svg = container.querySelector("svg");
  if (svg === null) {
    throw new Error("no svg rendered");
  }
  return svg;
}

describe("the perspective picks the accessory and the colour", () => {
  it.each([
    ["agent", "headset"],
    ["frontend", "laptop"],
    ["backend", "laptop"],
    ["qa", "magnifier"],
    ["architecture", "glasses-pencil"],
    ["infra", "wrench"],
    ["security", "shield"],
  ] as const)("%s wears the %s", (perspective, accessory) => {
    const svg = svgOf(
      render(<PerspectiveCharacter perspective={perspective} size={104} />).container,
    );
    expect(svg.dataset.perspective).toBe(perspective);
    expect(PERSPECTIVE_LOOKS[perspective].accessory).toBe(accessory);
    expect(svg.querySelector(`[data-accessory="${accessory}"]`)).not.toBeNull();
  });

  it("an unknown perspective is a neutral Ember with no accessory", () => {
    expect(characterPerspective("release-manager")).toBe("unknown");
    expect(characterPerspective("ci-gate")).toBe("unknown");
    expect(characterPerspective(undefined)).toBe("unknown");
    expect(characterPerspective("")).toBe("unknown");
    const svg = svgOf(
      render(<PerspectiveCharacter perspective="release-manager" size={104} />).container,
    );
    expect(svg.dataset.perspective).toBe("unknown");
    expect(svg.querySelector("[data-accessory]")).toBeNull();
    expect(PERSPECTIVE_LOOKS.unknown.color).toBe("#BFB2A8");
  });

  it("each perspective's colour is its token in both themes; frontend and backend share one", () => {
    for (const key of CHARACTER_PERSPECTIVES) {
      expect(PERSPECTIVE_LOOKS[key].color).toBe(tokens.color.perspective[key]);
      expect(PERSPECTIVE_LOOKS[key].light).toBe(light.color.perspective[key]);
    }
    expect(PERSPECTIVE_LOOKS.qa.color).toBe("#6EE7B7");
    expect(PERSPECTIVE_LOOKS.qa.light).toBe("#0B6F4D");
    expect(PERSPECTIVE_LOOKS.backend.color).toBe(PERSPECTIVE_LOOKS.frontend.color);
  });

  it("the accessory follows the theme through the perspective's token", () => {
    const svg = svgOf(render(<PerspectiveCharacter perspective="qa" size={104} />).container);
    expect(svg.getAttribute("style")).toContain("--fogon-color-perspective-qa");
    const unknown = svgOf(
      render(<PerspectiveCharacter perspective="mystery" size={104} />).container,
    );
    expect(unknown.getAttribute("style")).toContain("--fogon-color-ink-muted");
  });

  it("covers the agent and the six skills", () => {
    expect([...CHARACTER_PERSPECTIVES].sort()).toEqual(
      ["agent", "architecture", "backend", "frontend", "infra", "qa", "security"].sort(),
    );
  });
});

describe("the state picks the face, the colour and the extras", () => {
  const FACE: Record<StatusKey, string> = {
    idle: "sleepy",
    cooking: "focused",
    waiting: "curious",
    blocked: "worried",
    failed: "dazed",
    done: "proud",
  };
  const BODY: Record<StatusKey, string> = {
    idle: "embers",
    cooking: "fire",
    waiting: "fire",
    blocked: "fire",
    failed: "ash",
    done: "gold",
  };

  it.each(STATUS_KEYS)("%s has its own face and body", (state) => {
    const svg = svgOf(
      render(<PerspectiveCharacter perspective="frontend" state={state} size={104} />).container,
    );
    expect(svg.dataset.state).toBe(state);
    expect(svg.dataset.face).toBe(FACE[state]);
    expect(svg.dataset.body).toBe(BODY[state]);
  });

  it("each state brings its extras at full detail", () => {
    const extras = (state: StatusKey) => {
      const svg = svgOf(
        render(<PerspectiveCharacter perspective="frontend" state={state} size={104} />).container,
      );
      return [...svg.querySelectorAll("[data-extra]")].map((node) =>
        node.getAttribute("data-extra"),
      );
    };
    expect(extras("idle")).toContain("z");
    expect(extras("cooking")).toContain("sparks");
    expect(extras("waiting")).toContain("ticket");
    expect(extras("blocked")).toContain("sweat");
    expect(extras("failed")).toContain("smoke");
    // Done's sparks are its celebration: not on the first render.
    expect(extras("done")).not.toContain("sparks");
  });

  it("without a state the character rests, awake, with its resting face", () => {
    const dev = svgOf(render(<PerspectiveCharacter perspective="frontend" size={104} />).container);
    expect(dev.dataset.state).toBe("resting");
    expect(dev.dataset.face).toBe("focused");
    expect(dev.dataset.body).toBe("fire");
    const agent = svgOf(render(<PerspectiveCharacter perspective="agent" size={104} />).container);
    expect(agent.dataset.face).toBe("neutral");
    const qa = svgOf(render(<PerspectiveCharacter perspective="qa" size={104} />).container);
    expect(qa.dataset.face).toBe("curious");
  });
});

describe("done celebrates for about three seconds, and never on the first render", () => {
  it("hops when the state turns to done, not when it starts there", () => {
    reduceMotion(false);
    const { container, rerender } = render(
      <PerspectiveCharacter perspective="frontend" state="done" size={104} />,
    );
    expect(svgOf(container).dataset.celebrate).toBeUndefined();
    rerender(<PerspectiveCharacter perspective="frontend" state="cooking" size={104} />);
    rerender(<PerspectiveCharacter perspective="frontend" state="done" size={104} />);
    expect(svgOf(container).dataset.celebrate).toBe("true");
    expect(svgOf(container).querySelector('[data-extra="sparks"]')).not.toBeNull();
  });

  it("settles after the celebration", () => {
    vi.useFakeTimers();
    try {
      reduceMotion(false);
      const { container } = render(
        <PerspectiveCharacter perspective="frontend" state="done" size={104} celebrate />,
      );
      expect(svgOf(container).dataset.celebrate).toBe("true");
      act(() => {
        vi.advanceTimersByTime(3300);
      });
      expect(svgOf(container).dataset.celebrate).toBeUndefined();
    } finally {
      vi.useRealTimers();
    }
  });
});

describe("level of detail by size", () => {
  it("is a glyph up to 28 px, compact up to 55 px, full from 56 px", () => {
    expect(characterDetail(20)).toBe("glyph");
    expect(characterDetail(28)).toBe("glyph");
    expect(characterDetail(32)).toBe("compact");
    expect(characterDetail(40)).toBe("compact");
    expect(characterDetail(55)).toBe("compact");
    expect(characterDetail(56)).toBe("full");
    expect(characterDetail(128)).toBe("full");
  });

  it("a glyph keeps the silhouette, the eyes and the accessory, and drops hands, cheeks and extras", () => {
    const svg = svgOf(
      render(<PerspectiveCharacter perspective="agent" state="cooking" size={24} />).container,
    );
    expect(svg.dataset.detail).toBe("glyph");
    expect(svg.querySelector("[data-part='body']")).not.toBeNull();
    expect(svg.querySelector("[data-part='eyes']")).not.toBeNull();
    expect(svg.querySelector('[data-accessory="headset"]')).not.toBeNull();
    expect(svg.querySelector("[data-part='hands']")).toBeNull();
    expect(svg.querySelector("[data-part='cheeks']")).toBeNull();
    expect(svg.querySelector("[data-extra]")).toBeNull();
  });

  it("the glyph keeps the one extra that says the state when the face is too small: the sweat drop", () => {
    const svg = svgOf(
      render(<PerspectiveCharacter perspective="frontend" state="blocked" size={24} />).container,
    );
    expect(svg.querySelector('[data-extra="sweat"]')).not.toBeNull();
  });

  it("compact adds hands, cheeks and two sparks; full has every spark", () => {
    const compact = svgOf(
      render(<PerspectiveCharacter perspective="frontend" state="cooking" size={32} />).container,
    );
    expect(compact.dataset.detail).toBe("compact");
    expect(compact.querySelector("[data-part='hands']")).not.toBeNull();
    expect(compact.querySelector("[data-part='cheeks']")).not.toBeNull();
    expect(compact.querySelectorAll("[data-extra='sparks'] circle")).toHaveLength(2);
    const full = svgOf(
      render(<PerspectiveCharacter perspective="frontend" state="cooking" size={104} />).container,
    );
    expect(full.dataset.detail).toBe("full");
    expect(full.querySelectorAll("[data-extra='sparks'] circle")).toHaveLength(4);
  });

  it("the waiting ticket and the idle z need room: from compact and full only", () => {
    const ticket = (size: number) =>
      svgOf(
        render(<PerspectiveCharacter perspective="frontend" state="waiting" size={size} />)
          .container,
      ).querySelector('[data-extra="ticket"]');
    expect(ticket(24)).toBeNull();
    expect(ticket(32)).not.toBeNull();
    const z = (size: number) =>
      svgOf(
        render(<PerspectiveCharacter perspective="frontend" state="idle" size={size} />).container,
      ).querySelector('[data-extra="z"]');
    expect(z(40)).toBeNull();
    expect(z(56)).not.toBeNull();
  });

  it("the size sets a square box", () => {
    const svg = svgOf(render(<PerspectiveCharacter perspective="frontend" size={40} />).container);
    expect(svg.getAttribute("width")).toBe("40");
    expect(svg.getAttribute("height")).toBe("40");
  });
});

describe("the motion budget", () => {
  it("is lively at full detail and calm below it, unless the caller says otherwise", () => {
    reduceMotion(false);
    expect(
      svgOf(render(<PerspectiveCharacter perspective="qa" size={104} />).container).dataset.motion,
    ).toBe("lively");
    expect(
      svgOf(render(<PerspectiveCharacter perspective="qa" size={32} />).container).dataset.motion,
    ).toBe("calm");
    expect(
      svgOf(render(<PerspectiveCharacter perspective="qa" size={104} motion="calm" />).container)
        .dataset.motion,
    ).toBe("calm");
    expect(
      svgOf(render(<PerspectiveCharacter perspective="qa" size={32} motion="still" />).container)
        .dataset.motion,
    ).toBe("still");
  });

  it("a glyph is never lively: lists stay calm", () => {
    reduceMotion(false);
    expect(
      svgOf(render(<PerspectiveCharacter perspective="qa" size={24} motion="lively" />).container)
        .dataset.motion,
    ).toBe("calm");
  });

  it("in a list only cooking and waiting loop, and idle only breathes", () => {
    // The rules for calm motion name these states and no other.
    const calm = css.slice(css.indexOf("/* calm:"), css.indexOf("/* lively:"));
    expect(calm).toContain('[data-state="cooking"]');
    expect(calm).toContain('[data-state="waiting"]');
    expect(calm).toContain('[data-state="idle"]');
    for (const state of ["blocked", "failed", "resting"]) {
      expect(calm).not.toContain(`[data-state="${state}"]`);
    }
  });

  it("loops animate only transform and opacity", () => {
    const keyframes = [...css.matchAll(/@keyframes rc-[\w-]+\s*{([\s\S]*?)\n}/g)].map((m) => m[1]);
    expect(keyframes.length).toBeGreaterThan(5);
    for (const body of keyframes) {
      for (const [, property] of (body ?? "").matchAll(/([a-z-]+):/g)) {
        expect(["transform", "opacity"]).toContain(property);
      }
    }
  });

  it("pauses while off screen", () => {
    expect(css).toMatch(/\.rc\[data-offscreen\][^{]*{[^}]*animation-play-state: paused/);
  });
});

describe("reduced motion", () => {
  it("stops every loop: the state is in the face and the colour only", () => {
    reduceMotion(true);
    for (const state of STATUS_KEYS) {
      const { container, unmount } = render(
        <PerspectiveCharacter perspective="frontend" state={state} size={104} motion="lively" />,
      );
      const svg = svgOf(container);
      expect(svg.dataset.motion).toBe("still");
      expect(svg.dataset.face).toBeDefined();
      unmount();
    }
  });

  it("does not celebrate", () => {
    reduceMotion(true);
    const { container } = render(
      <PerspectiveCharacter perspective="frontend" state="done" size={104} celebrate />,
    );
    expect(svgOf(container).dataset.celebrate).toBeUndefined();
  });

  it("the stylesheet stops the character under prefers-reduced-motion", () => {
    expect(css).toMatch(
      /@media \(prefers-reduced-motion: reduce\)\s*{[\s\S]*?\.rc\.rc\.rc \*\s*{\s*animation: none;/,
    );
  });
});

describe("accessible name", () => {
  it("says the perspective and the state", () => {
    const { getByRole } = render(
      <PerspectiveCharacter perspective="frontend" state="cooking" size={32} />,
    );
    expect(getByRole("img", { name: "Frontend, cooking" })).toBeDefined();
    expect(characterLabel("agent", "waiting")).toBe("Agent, waiting on you");
    expect(characterLabel("security", "failed")).toBe("Security, failed");
    expect(characterLabel("qa", undefined)).toBe("QA");
    expect(characterLabel("unknown", "idle")).toBe("Perspective, idle");
  });

  it("takes the caller's label", () => {
    const { getByRole } = render(<PerspectiveCharacter perspective="qa" label="Quinn" size={32} />);
    expect(getByRole("img", { name: "Quinn" })).toBeDefined();
  });

  it("is hidden when the caller already names it", () => {
    const svg = svgOf(
      render(<PerspectiveCharacter perspective="qa" decorative size={32} />).container,
    );
    expect(svg.getAttribute("aria-hidden")).toBe("true");
    expect(svg.getAttribute("role")).toBeNull();
    expect(svg.getAttribute("aria-label")).toBeNull();
  });
});
