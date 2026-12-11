import type { CSSProperties } from "react";
import { useReducedMotion } from "../motion.ts";
import { type EmberState, faceForState } from "../state.ts";
import { BODY } from "./character-parts.tsx";
import { type EmberFace, Face, paletteFor } from "./faces.tsx";
import { Gear, isGearPerspective, NEUTRAL_PERSPECTIVE_COLOR } from "./gear.tsx";

export interface EmberProps {
  /** The expression. Defaults to the face of `state`. */
  face?: EmberFace;
  /** A perspective with gear (`agent`, `security`…); anything else (such as `qa`) has no accessory and a neutral colour. */
  perspective?: string;
  /** The motion. Defaults to `idle`. */
  state?: EmberState;
  /** The width in px; the height keeps the kit's proportions. */
  size?: number;
  /** An accessible name. Defaults to a description of perspective, face and state. */
  label?: string;
}

/** Spark positions of the `shipped` burst (the kit's celebration). */
const SPARKS = [
  { cx: 40, cy: 30, r: 2.5, delay: "0s" },
  { cx: 78, cy: 22, r: 2, delay: "0.6s" },
  { cx: 62, cy: 12, r: 2.2, delay: "1.1s" },
  { cx: 88, cy: 40, r: 1.8, delay: "1.5s" },
] as const;

/** Ember, the mascot: a face, a perspective's gear and a state's motion. */
export function Ember({ face, perspective, state = "idle", size = 64, label }: EmberProps) {
  const reduced = useReducedMotion();
  const shownFace = face ?? faceForState(state);
  const palette = paletteFor(shownFace);
  const geared = isGearPerspective(perspective) ? perspective : undefined;
  const plain = perspective !== undefined && geared === undefined;
  // Under reduced motion every loop is stopped here as well as in brand.css, so it holds without the stylesheet.
  const still: CSSProperties | undefined = reduced ? { animationName: "none" } : undefined;
  const delayed = (delay: string): CSSProperties => ({ ...still, animationDelay: delay });
  const name = label ?? `Ember, ${perspective ?? "no perspective"}, ${shownFace}, ${state}`;

  return (
    <svg
      xmlns="http://www.w3.org/2000/svg"
      className="fe"
      width={size}
      height={Math.round((size * 142) / 145)}
      viewBox="-8 -6 145 142"
      role="img"
      aria-label={name}
      data-ember=""
      data-face={shownFace}
      data-perspective={perspective ?? ""}
      data-state={state}
      data-motion={reduced ? "reduced" : "full"}
      style={still}
    >
      {state === "shipped" &&
        SPARKS.map((spark) => (
          <circle
            key={spark.delay}
            className="fe-sp"
            style={delayed(spark.delay)}
            cx={spark.cx}
            cy={spark.cy}
            r={spark.r}
            fill="#FFD166"
          />
        ))}
      <circle
        className="fe-h"
        style={still}
        cx="12"
        cy="96"
        r="6.5"
        fill={plain ? NEUTRAL_PERSPECTIVE_COLOR : palette.hands}
      />
      <circle
        className="fe-h fe-h2"
        style={delayed("0.6s")}
        cx="108"
        cy="96"
        r="6.5"
        fill={plain ? NEUTRAL_PERSPECTIVE_COLOR : palette.hands}
      />
      <g className="fe-bd" style={still}>
        <path d={BODY.outer} fill={palette.outer} />
      </g>
      <path className="fe-t fe-t2" style={still} d={BODY.tongueLeft} fill={palette.outer} />
      <path className="fe-t" style={still} d={BODY.tongueCentre} fill={palette.outer} />
      <path className="fe-t fe-t3" style={still} d={BODY.tongueRight} fill={palette.outer} />
      <path d={BODY.mid} fill={palette.mid} />
      <path className="fe-t fe-t2" style={still} d={BODY.midTongue} fill={palette.mid} />
      <path d={BODY.core} fill={palette.core} />
      <ellipse cx="38" cy="93" rx="5.5" ry="3.2" fill="#FF4D4D" opacity="0.35" />
      <ellipse cx="82" cy="93" rx="5.5" ry="3.2" fill="#FF4D4D" opacity="0.35" />
      <Face face={shownFace} still={reduced} />
      <Gear perspective={geared} />
    </svg>
  );
}
