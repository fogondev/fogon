import { render } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import architect from "../../../design/brand/brigade/ember-architect.svg?raw";
import chiefOfStaff from "../../../design/brand/brigade/ember-chief-of-staff.svg?raw";
import ciso from "../../../design/brand/brigade/ember-ciso.svg?raw";
import developer from "../../../design/brand/brigade/ember-developer.svg?raw";
import devops from "../../../design/brand/brigade/ember-devops.svg?raw";
import curious from "../../../design/brand/ember/ember-curious.svg?raw";
import focused from "../../../design/brand/ember/ember-focused.svg?raw";
import happy from "../../../design/brand/ember/ember-happy.svg?raw";
import neutral from "../../../design/brand/ember/ember-neutral.svg?raw";
import sleepy from "../../../design/brand/ember/ember-sleepy.svg?raw";
import worried from "../../../design/brand/ember/ember-worried.svg?raw";
import mark from "../../../design/brand/logo/fogon-mark.svg?raw";
import wordmarkKit from "../../../design/brand/logo/fogon-wordmark.svg?raw";
import tokens from "../../../design/tokens.json";
import {
  EMBER_STATES,
  Ember,
  enterTransition,
  FACES,
  FogonMark,
  GEAR_PERSPECTIVES,
  PERSPECTIVE_RESTING_FACE,
  Wordmark,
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

/** Every `d="..."` of a kit SVG. */
function pathsOf(svg: string): string[] {
  return [...svg.matchAll(/ d="([^"]+)"/g)].map((match) => match[1] ?? "");
}

const KIT_FACES = { neutral, curious, focused, happy, sleepy, worried };
const KIT_GEAR = {
  agent: chiefOfStaff,
  architecture: architect,
  frontend: developer,
  backend: developer,
  infra: devops,
  security: ciso,
};

describe("AC11: render from the kit's SVGs", () => {
  it.each(FACES)("the %s face draws every path of the kit's face", (face) => {
    const { container } = render(<Ember face={face} />);
    for (const d of pathsOf(KIT_FACES[face])) {
      expect(container.innerHTML).toContain(`d="${d}"`);
    }
  });

  it.each(GEAR_PERSPECTIVES)("the %s perspective draws the kit's gear", (perspective) => {
    // The kit's SVGs wear the resting face, so that is the face to compare with.
    const { container } = render(
      <Ember face={PERSPECTIVE_RESTING_FACE[perspective]} perspective={perspective} />,
    );
    for (const d of pathsOf(KIT_GEAR[perspective])) {
      expect(container.innerHTML).toContain(`d="${d}"`);
    }
    expect(container.querySelector("[data-gear]")).not.toBeNull();
  });

  it("the mark draws the kit's mark", () => {
    const { container } = render(<FogonMark />);
    for (const d of pathsOf(mark)) {
      expect(container.innerHTML).toContain(`d="${d}"`);
    }
  });

  it("the wordmark is outlines: no <text>, no font reference, and the kit's flame accent", () => {
    const { container } = render(<Wordmark />);
    const html = container.innerHTML;
    expect(container.querySelector("text")).toBeNull();
    expect(html).not.toMatch(/font/i);
    expect(html).not.toMatch(/@font-face|<style/i);
    for (const d of pathsOf(wordmarkKit)) {
      expect(html).toContain(`d="${d}"`);
    }
  });
});

describe("AC12: every combination renders", () => {
  const perspectives = [...GEAR_PERSPECTIVES, "qa"];
  it("6 faces x 7 perspectives (6 with gear, one without), in the 6 states", () => {
    let count = 0;
    for (const face of FACES) {
      for (const perspective of perspectives) {
        for (const state of EMBER_STATES) {
          const { container, unmount } = render(
            <Ember face={face} perspective={perspective} state={state} />,
          );
          const svg = container.querySelector("svg");
          expect(svg?.getAttribute("data-face")).toBe(face);
          expect(svg?.getAttribute("data-state")).toBe(state);
          expect(svg?.getAttribute("role")).toBe("img");
          unmount();
          count += 1;
        }
      }
    }
    expect(count).toBe(6 * 7 * 6);
  });

  it("a perspective with no gear has no accessory", () => {
    const { container } = render(<Ember perspective="qa" />);
    expect(container.querySelector("[data-gear]")).toBeNull();
    expect(container.querySelector("svg")?.getAttribute("data-perspective")).toBe("qa");
  });

  it("the face follows the state when none is given", () => {
    const { container } = render(<Ember state="blocked" />);
    expect(container.querySelector("svg")?.getAttribute("data-face")).toBe("worried");
  });

  it("sparks only burst in the shipped state", () => {
    expect(render(<Ember state="shipped" />).container.querySelectorAll(".fe-sp")).toHaveLength(4);
    expect(render(<Ember state="working" />).container.querySelectorAll(".fe-sp")).toHaveLength(0);
  });

  it("size sets the width", () => {
    const { container } = render(<Ember size={120} />);
    expect(container.querySelector("svg")?.getAttribute("width")).toBe("120");
  });
});

describe("AC14: reduced motion", () => {
  const ANIMATED = ".fe-t, .fe-bd, .fe-h, .fe-sp, .fe-eye";

  it("stops every loop of Ember", () => {
    reduceMotion(true);
    for (const state of EMBER_STATES) {
      const { container, unmount } = render(
        <Ember state={state} face="neutral" perspective="frontend" />,
      );
      const root = container.querySelector("svg");
      expect(root?.getAttribute("data-motion")).toBe("reduced");
      expect(root?.getAttribute("style")).toContain("animation-name: none");
      const animated = container.querySelectorAll(ANIMATED);
      expect(animated.length).toBeGreaterThan(0);
      for (const element of animated) {
        expect(element.getAttribute("style")).toContain("animation-name: none");
      }
      unmount();
    }
  });

  it("stops the animated mark", () => {
    reduceMotion(true);
    const { container } = render(<FogonMark animated />);
    expect(container.querySelector("svg")?.getAttribute("data-animated")).toBe("false");
    for (const element of container.querySelectorAll(ANIMATED)) {
      expect(element.getAttribute("style")).toContain("animation-name: none");
    }
  });

  it("lets the animated mark run when motion is allowed, and keeps the plain mark still", () => {
    reduceMotion(false);
    const live = render(<FogonMark animated />).container;
    expect(live.querySelector("svg")?.getAttribute("data-animated")).toBe("true");
    expect(live.querySelector(".fe-t")?.getAttribute("style")).toBeNull();
    const still = render(<FogonMark />).container;
    expect(still.querySelector("svg")?.getAttribute("data-animated")).toBe("false");
    expect(still.querySelector(".fe-t")?.getAttribute("style")).toContain("animation-name: none");
  });

  it("does not clear the loops when motion is allowed", () => {
    reduceMotion(false);
    const { container } = render(<Ember state="working" />);
    expect(container.querySelector("svg")?.getAttribute("data-motion")).toBe("full");
    expect(container.querySelector(".fe-t")?.getAttribute("style")).toBeNull();
  });

  it("UI transitions keep only opacity", () => {
    const reduced = enterTransition(true);
    expect(Object.keys(reduced.initial)).toEqual(["opacity"]);
    expect(Object.keys(reduced.animate)).toEqual(["opacity"]);
    expect(Object.keys(enterTransition(false).animate)).toContain("y");
  });

  it("the stylesheet stops every loop under prefers-reduced-motion", () => {
    expect(css).toMatch(
      /@media \(prefers-reduced-motion: reduce\)\s*{[\s\S]*?\.fe\.fe\.fe \*\s*{\s*animation: none;/,
    );
  });
});

describe("the stylesheet uses the motion tokens of tokens.json", () => {
  const { motion } = tokens;
  it("has the durations and easing of the kit", () => {
    expect(motion["flame-tongue-a"]).toBe("1.3s cubic-bezier(.45,.05,.55,.95) infinite");
    expect(css).toContain(
      "calc(1.3s * var(--fe-speed, 1)) cubic-bezier(0.45, 0.05, 0.55, 0.95) infinite",
    );
    expect(css).toContain(`calc(${motion["flame-tongue-b"]} * var(--fe-speed, 1))`);
    expect(css).toContain(`calc(${motion["flame-tongue-c"]} * var(--fe-speed, 1))`);
    expect(css).toContain(
      `animation: fe-bd ${motion["body-breathe"].replace(" infinite", "")} infinite`,
    );
    expect(css).toContain(`fe-hv ${motion["hands-hover"].replace(" infinite", "")} infinite`);
    expect(css).toContain(`fe-sp ${motion.spark.replace(" infinite", "")} infinite`);
    expect(css).toContain(`fe-bl ${motion.blink}`);
  });
});
