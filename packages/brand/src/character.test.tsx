import { STATUS_KEYS, type StatusKey } from "@fogon/ui-tokens/status";
import { act, render } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import tokens from "../../../design/tokens.json";
import light from "../../ui-tokens/src/light.json";
import {
  CHARACTER_ROLES,
  characterDetail,
  characterLabel,
  characterRole,
  ROLE_LOOKS,
  RoleCharacter,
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

describe("the role picks the accessory and the colour", () => {
  it.each([
    ["chief-of-staff", "headset"],
    ["developer", "laptop"],
    ["qa", "magnifier"],
    ["architect", "glasses-pencil"],
    ["devops", "wrench"],
    ["ciso", "shield"],
  ] as const)("%s wears the %s", (role, accessory) => {
    const svg = svgOf(render(<RoleCharacter station={role} size={104} />).container);
    expect(svg.dataset.role).toBe(role);
    expect(svg.querySelector(`[data-accessory="${accessory}"]`)).not.toBeNull();
  });

  it("the CI gate is chosen by its agent name, since fogond reports its role as devops", () => {
    expect(characterRole("devops", "ci-gate")).toBe("ci-gate");
    expect(characterRole("devops", "deployer")).toBe("devops");
    expect(characterRole(undefined, "ci-gate")).toBe("ci-gate");
    const svg = svgOf(
      render(<RoleCharacter station="devops" agent="ci-gate" size={104} />).container,
    );
    expect(svg.dataset.role).toBe("ci-gate");
    expect(svg.querySelector('[data-accessory="thermometer"]')).not.toBeNull();
    expect(svg.querySelector('[data-accessory="wrench"]')).toBeNull();
  });

  it("an unknown role is a neutral Ember with no accessory", () => {
    expect(characterRole("release-manager")).toBe("unknown");
    expect(characterRole(undefined)).toBe("unknown");
    expect(characterRole("")).toBe("unknown");
    const svg = svgOf(render(<RoleCharacter station="release-manager" size={104} />).container);
    expect(svg.dataset.role).toBe("unknown");
    expect(svg.querySelector("[data-accessory]")).toBeNull();
    expect(ROLE_LOOKS.unknown.color).toBe("#BFB2A8");
  });

  it("each role's colour is its token in both themes, with the brief's values for QA and the CI gate", () => {
    for (const role of ["chief-of-staff", "architect", "developer", "devops", "ciso"] as const) {
      expect(ROLE_LOOKS[role].color).toBe(tokens.color.role[role]);
      expect(ROLE_LOOKS[role].light).toBe(light.color.role[role]);
    }
    expect(ROLE_LOOKS.qa.color).toBe("#6EE7B7");
    expect(ROLE_LOOKS.qa.light).toBe("#0B6F4D");
    expect(ROLE_LOOKS["ci-gate"].color).toBe("#A9B4CC");
    expect(ROLE_LOOKS["ci-gate"].light).toBe("#44526F");
    expect(tokens.color.role.qa).toBe("#6EE7B7");
    expect(tokens.color.role["ci-gate"]).toBe("#A9B4CC");
    expect(light.color.role.qa).toBe("#0B6F4D");
    expect(light.color.role["ci-gate"]).toBe("#44526F");
  });

  it("the accessory follows the theme through the role's token", () => {
    const svg = svgOf(render(<RoleCharacter station="qa" size={104} />).container);
    expect(svg.getAttribute("style")).toContain("--fogon-color-role-qa");
    const unknown = svgOf(render(<RoleCharacter station="mystery" size={104} />).container);
    expect(unknown.getAttribute("style")).toContain("--fogon-color-ink-muted");
  });

  it("covers the v1 brigade, the CI gate and the legacy stations", () => {
    expect([...CHARACTER_ROLES].sort()).toEqual(
      ["architect", "chief-of-staff", "ci-gate", "ciso", "developer", "devops", "qa"].sort(),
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
      render(<RoleCharacter station="developer" state={state} size={104} />).container,
    );
    expect(svg.dataset.state).toBe(state);
    expect(svg.dataset.face).toBe(FACE[state]);
    expect(svg.dataset.body).toBe(BODY[state]);
  });

  it("each state brings its extras at full detail", () => {
    const extras = (state: StatusKey) => {
      const svg = svgOf(
        render(<RoleCharacter station="developer" state={state} size={104} />).container,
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

  it("without a state the station rests, awake, with its role's resting face", () => {
    const dev = svgOf(render(<RoleCharacter station="developer" size={104} />).container);
    expect(dev.dataset.state).toBe("resting");
    expect(dev.dataset.face).toBe("focused");
    expect(dev.dataset.body).toBe("fire");
    const chief = svgOf(render(<RoleCharacter station="chief-of-staff" size={104} />).container);
    expect(chief.dataset.face).toBe("neutral");
    const qa = svgOf(render(<RoleCharacter station="qa" size={104} />).container);
    expect(qa.dataset.face).toBe("curious");
  });
});

describe("done celebrates for about three seconds, and never on the first render", () => {
  it("hops when the state turns to done, not when it starts there", () => {
    reduceMotion(false);
    const { container, rerender } = render(
      <RoleCharacter station="developer" state="done" size={104} />,
    );
    expect(svgOf(container).dataset.celebrate).toBeUndefined();
    rerender(<RoleCharacter station="developer" state="cooking" size={104} />);
    rerender(<RoleCharacter station="developer" state="done" size={104} />);
    expect(svgOf(container).dataset.celebrate).toBe("true");
    expect(svgOf(container).querySelector('[data-extra="sparks"]')).not.toBeNull();
  });

  it("settles after the celebration", () => {
    vi.useFakeTimers();
    try {
      reduceMotion(false);
      const { container } = render(
        <RoleCharacter station="developer" state="done" size={104} celebrate />,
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
      render(<RoleCharacter station="chief-of-staff" state="cooking" size={24} />).container,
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
      render(<RoleCharacter station="developer" state="blocked" size={24} />).container,
    );
    expect(svg.querySelector('[data-extra="sweat"]')).not.toBeNull();
  });

  it("compact adds hands, cheeks and two sparks; full has every spark", () => {
    const compact = svgOf(
      render(<RoleCharacter station="developer" state="cooking" size={32} />).container,
    );
    expect(compact.dataset.detail).toBe("compact");
    expect(compact.querySelector("[data-part='hands']")).not.toBeNull();
    expect(compact.querySelector("[data-part='cheeks']")).not.toBeNull();
    expect(compact.querySelectorAll("[data-extra='sparks'] circle")).toHaveLength(2);
    const full = svgOf(
      render(<RoleCharacter station="developer" state="cooking" size={104} />).container,
    );
    expect(full.dataset.detail).toBe("full");
    expect(full.querySelectorAll("[data-extra='sparks'] circle")).toHaveLength(4);
  });

  it("the waiting ticket and the idle z need room: from compact and full only", () => {
    const ticket = (size: number) =>
      svgOf(
        render(<RoleCharacter station="developer" state="waiting" size={size} />).container,
      ).querySelector('[data-extra="ticket"]');
    expect(ticket(24)).toBeNull();
    expect(ticket(32)).not.toBeNull();
    const z = (size: number) =>
      svgOf(
        render(<RoleCharacter station="developer" state="idle" size={size} />).container,
      ).querySelector('[data-extra="z"]');
    expect(z(40)).toBeNull();
    expect(z(56)).not.toBeNull();
  });

  it("the size sets a square box", () => {
    const svg = svgOf(render(<RoleCharacter station="developer" size={40} />).container);
    expect(svg.getAttribute("width")).toBe("40");
    expect(svg.getAttribute("height")).toBe("40");
  });
});

describe("the motion budget", () => {
  it("is lively at full detail and calm below it, unless the caller says otherwise", () => {
    reduceMotion(false);
    expect(svgOf(render(<RoleCharacter station="qa" size={104} />).container).dataset.motion).toBe(
      "lively",
    );
    expect(svgOf(render(<RoleCharacter station="qa" size={32} />).container).dataset.motion).toBe(
      "calm",
    );
    expect(
      svgOf(render(<RoleCharacter station="qa" size={104} motion="calm" />).container).dataset
        .motion,
    ).toBe("calm");
    expect(
      svgOf(render(<RoleCharacter station="qa" size={32} motion="still" />).container).dataset
        .motion,
    ).toBe("still");
  });

  it("a glyph is never lively: lists stay calm", () => {
    reduceMotion(false);
    expect(
      svgOf(render(<RoleCharacter station="qa" size={24} motion="lively" />).container).dataset
        .motion,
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
        <RoleCharacter station="developer" state={state} size={104} motion="lively" />,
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
      <RoleCharacter station="developer" state="done" size={104} celebrate />,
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
  it("says the role and the state", () => {
    const { getByRole } = render(<RoleCharacter station="developer" state="cooking" size={32} />);
    expect(getByRole("img", { name: "Developer, cooking" })).toBeDefined();
    expect(characterLabel("chief-of-staff", "waiting")).toBe("Chief of Staff, waiting on you");
    expect(characterLabel("ci-gate", "failed")).toBe("CI gate, failed");
    expect(characterLabel("qa", undefined)).toBe("QA");
    expect(characterLabel("unknown", "idle")).toBe("Station, idle");
  });

  it("takes the caller's label", () => {
    const { getByRole } = render(<RoleCharacter station="qa" label="Quinn" size={32} />);
    expect(getByRole("img", { name: "Quinn" })).toBeDefined();
  });

  it("is hidden when the caller already names it", () => {
    const svg = svgOf(render(<RoleCharacter station="qa" decorative size={32} />).container);
    expect(svg.getAttribute("aria-hidden")).toBe("true");
    expect(svg.getAttribute("role")).toBeNull();
    expect(svg.getAttribute("aria-label")).toBeNull();
  });
});
