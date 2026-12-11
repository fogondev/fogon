import type { StatusKey } from "@fogon/ui-tokens/status";
import { type CSSProperties, useEffect, useRef, useState } from "react";
import { useReducedMotion } from "../motion.ts";
import { useOffscreenPause } from "../offscreen.ts";
import {
  Body,
  type BodyKind,
  Burst,
  type CharacterDetail,
  Cheeks,
  Face,
  FRAMES,
  Held,
  handColor,
  lidColor,
  needleAngle,
  Smoke,
  Snore,
  Sparks,
  Sweat,
  Ticket,
  Worn,
} from "./character-parts.tsx";
import {
  type CharacterFace,
  type CharacterPerspective,
  characterLabel,
  characterPerspective,
  PERSPECTIVE_LOOKS,
} from "./perspectives.ts";

/**
 * How much the character moves. `lively` runs every loop of its state (a hero, a profile tile); `calm` is the list
 * budget: only cooking and waiting loop and idle breathes, so six characters in a row never become a disco; `still`
 * runs nothing (reduced motion always means still).
 */
export type CharacterMotion = "lively" | "calm" | "still";

/** How long done hops before it settles: four hops of 0.8 s. */
export const CELEBRATION_MS = 3200;

/** The level of detail of a size in px: a glyph up to 28 px, compact up to 55 px, full from 56 px. */
export function characterDetail(size: number): CharacterDetail {
  if (size < 32) {
    return "glyph";
  }
  return size < 56 ? "compact" : "full";
}

function faceFor(perspective: CharacterPerspective, state: StatusKey | undefined): CharacterFace {
  switch (state) {
    case undefined:
      return PERSPECTIVE_LOOKS[perspective].resting;
    case "idle":
      return "sleepy";
    case "cooking":
      return "focused";
    case "waiting":
      return "curious";
    case "blocked":
      return "worried";
    case "failed":
      return "dazed";
    case "done":
      return "proud";
  }
}

function bodyFor(state: StatusKey | undefined): BodyKind {
  switch (state) {
    case "idle":
      return "embers";
    case "failed":
      return "ash";
    case "done":
      return "gold";
    default:
      return "fire";
  }
}

/** A small, stable phase per character, so a row of characters never moves in lockstep. */
function phaseOf(key: string): string {
  let hash = 0;
  for (const char of key) {
    hash = (hash * 31 + (char.codePointAt(0) ?? 0)) % 997;
  }
  return `${-((hash % 7) * 0.13).toFixed(2)}s`;
}

/** Props of {@link PerspectiveCharacter}. */
export interface PerspectiveCharacterProps {
  /** The perspective: the agent itself (`agent`) or a skill it loads (`security`, `qa`…), like Ember's and PerspectiveAvatar's `perspective`. */
  perspective?: string;
  /** The agent's name; only offsets the animation phase so a row of characters never moves in lockstep. */
  agent?: string;
  /** The state, in the status vocabulary. Without one the character rests: awake, still, its resting face. */
  state?: StatusKey;
  /** The width and height in px (20 to 128); the size picks the level of detail. */
  size?: number;
  /** The motion budget; defaults to `lively` from 56 px and `calm` below. A glyph is never lively. */
  motion?: CharacterMotion;
  /** Hop now (done only). By default done hops when the state turns to done, never on the first render. */
  celebrate?: boolean;
  /** The accessible name; defaults to perspective and state ("Frontend, cooking"). */
  label?: string;
  /** Hidden from assistive technology, when the caller already names the perspective. */
  decorative?: boolean;
  className?: string;
}

/**
 * A perspective: Ember wearing its accessory in its colour, with the face, colour and motion of its state
 * (`design/ui-design.md`). The brand's own Ember stays for brand moments.
 */
export function PerspectiveCharacter({
  perspective,
  agent,
  state,
  size = 64,
  motion,
  celebrate,
  label,
  decorative = false,
  className,
}: PerspectiveCharacterProps) {
  const reduced = useReducedMotion();
  const key = characterPerspective(perspective);
  const look = PERSPECTIVE_LOOKS[key];
  const detail = characterDetail(size);
  const wanted = motion ?? (detail === "full" ? "lively" : "calm");
  const moving: CharacterMotion =
    reduced || wanted === "still" ? "still" : detail === "glyph" ? "calm" : wanted;
  const celebrating = useCelebration(state, celebrate) && moving !== "still";
  const ref = useRef<SVGSVGElement>(null);
  useOffscreenPause(ref, moving !== "still");

  const face = faceFor(key, state);
  const body = bodyFor(state);
  const shownState = state ?? "resting";
  const hands = detail !== "glyph";
  const name = label ?? characterLabel(key, state);
  const style = {
    color: `var(${look.token}, ${look.color})`,
    "--rc-phase": phaseOf(agent ?? perspective ?? key),
  } as CSSProperties;

  return (
    <svg
      ref={ref}
      xmlns="http://www.w3.org/2000/svg"
      className={className === undefined ? "rc" : `rc ${className}`}
      width={size}
      height={size}
      viewBox={FRAMES[detail]}
      role={decorative ? undefined : "img"}
      aria-label={decorative ? undefined : name}
      aria-hidden={decorative ? true : undefined}
      data-character=""
      data-perspective={key}
      data-state={shownState}
      data-face={face}
      data-body={body}
      data-detail={detail}
      data-motion={moving}
      data-celebrate={celebrating ? "true" : undefined}
      style={style}
    >
      <g className="rc-fig">
        <Body kind={body} />
        {hands && <Cheeks kind={body} />}
        <Face face={face} detail={detail} lid={lidColor(body)} />
        {look.accessory !== null && (
          <Worn accessory={look.accessory} detail={detail} needle={needleAngle(shownState)} />
        )}
        {hands && (
          <g data-part="hands">
            <g className="rc-h rc-h1">
              {state === "waiting" && <Ticket detail={detail} />}
              <circle cx="12" cy="96" r="6.5" fill={handColor(body)} />
            </g>
            <g className="rc-h rc-h2">
              <Held accessory={look.accessory} />
              <circle cx="108" cy="96" r="6.5" fill={handColor(body)} />
            </g>
          </g>
        )}
        {state === "blocked" && <Sweat detail={detail} />}
      </g>
      {detail !== "glyph" && state === "cooking" && <Sparks detail={detail} />}
      {detail !== "glyph" && celebrating && state === "done" && <Burst detail={detail} />}
      {detail === "full" && state === "idle" && <Snore />}
      {detail === "full" && state === "failed" && <Smoke />}
    </svg>
  );
}

/**
 * Whether done is celebrating: from the moment the state turns to done (or `celebrate` asks for it) for
 * {@link CELEBRATION_MS}. A station that is already done on the first render does not hop.
 */
function useCelebration(state: StatusKey | undefined, celebrate: boolean | undefined): boolean {
  const [since, setSince] = useState<number | null>(() => (celebrate === true ? 0 : null));
  const previous = useRef(state);
  useEffect(() => {
    if (previous.current !== state && state === "done" && celebrate !== false) {
      setSince((count) => (count ?? 0) + 1);
    }
    previous.current = state;
  }, [state, celebrate]);
  useEffect(() => {
    if (since === null) {
      return;
    }
    const timer = setTimeout(() => setSince(null), CELEBRATION_MS);
    return () => clearTimeout(timer);
  }, [since]);
  return since !== null && state === "done";
}
