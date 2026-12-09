import type { CSSProperties } from "react";
import { useReducedMotion } from "../motion.ts";
import { type EmberState, faceForState } from "../state.ts";
import { type EmberFace, Face, paletteFor } from "./faces.tsx";
import { CUSTOM_STATION_COLOR, Gear, isBrigadeStation } from "./gear.tsx";

export interface EmberProps {
  /** The expression. Defaults to the face of `state`. */
  face?: EmberFace;
  /** One of the five stations; anything else (such as `qa`) is a custom station: neutral, no accessory. */
  station?: string;
  /** The motion. Defaults to `idle`. */
  state?: EmberState;
  /** The width in px; the height keeps the kit's proportions. */
  size?: number;
  /** An accessible name. Defaults to a description of station, face and state. */
  label?: string;
}

/** Spark positions of the `shipped` burst (the kit's celebration). */
const SPARKS = [
  { cx: 40, cy: 30, r: 2.5, delay: "0s" },
  { cx: 78, cy: 22, r: 2, delay: "0.6s" },
  { cx: 62, cy: 12, r: 2.2, delay: "1.1s" },
  { cx: 88, cy: 40, r: 1.8, delay: "1.5s" },
] as const;

/** Ember, the mascot: a face, a station's gear and a state's motion (`design/brigade.md`). */
export function Ember({ face, station, state = "idle", size = 64, label }: EmberProps) {
  const reduced = useReducedMotion();
  const shownFace = face ?? faceForState(state);
  const palette = paletteFor(shownFace);
  const brigade = isBrigadeStation(station) ? station : undefined;
  const custom = station !== undefined && brigade === undefined;
  // Under reduced motion every loop is stopped here as well as in brand.css, so it holds without the stylesheet.
  const still: CSSProperties | undefined = reduced ? { animationName: "none" } : undefined;
  const delayed = (delay: string): CSSProperties => ({ ...still, animationDelay: delay });
  const name = label ?? `Ember, ${station ?? "no station"}, ${shownFace}, ${state}`;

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
      data-station={station ?? ""}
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
        fill={custom ? CUSTOM_STATION_COLOR : palette.hands}
      />
      <circle
        className="fe-h fe-h2"
        style={delayed("0.6s")}
        cx="108"
        cy="96"
        r="6.5"
        fill={custom ? CUSTOM_STATION_COLOR : palette.hands}
      />
      <g className="fe-bd" style={still}>
        <path
          d="M60 116 C37 116 21 100 21 79 C21 64 30 54 42 50 L78 50 C90 54 99 64 99 79 C99 100 83 116 60 116 Z"
          fill={palette.outer}
        />
      </g>
      <path
        className="fe-t fe-t2"
        style={still}
        d="M28 74 C24 58 27 44 33 31 C40 43 50 53 52 68 Z"
        fill={palette.outer}
      />
      <path
        className="fe-t"
        style={still}
        d="M40 72 C42 46 51 23 63 4 C70 23 82 42 82 72 Z"
        fill={palette.outer}
      />
      <path
        className="fe-t fe-t3"
        style={still}
        d="M70 72 C73 54 81 41 92 27 C97 45 97 60 92 74 Z"
        fill={palette.outer}
      />
      <path
        d="M60 111 C44 111 33 100 33 86 C33 77 38 70 45 66 L75 66 C82 70 87 77 87 86 C87 100 76 111 60 111 Z"
        fill={palette.mid}
      />
      <path
        className="fe-t fe-t2"
        style={still}
        d="M45 78 C47 62 54 49 63 38 C69 51 76 62 77 78 Z"
        fill={palette.mid}
      />
      <path
        d="M60 107 C51 107 45 101 45 93 C45 86 50 80 56 75 C58 82 64 85 69 89 C72 92 75 96 75 99 C75 104 68 107 60 107 Z"
        fill={palette.core}
      />
      <ellipse cx="38" cy="93" rx="5.5" ry="3.2" fill="#FF4D4D" opacity="0.35" />
      <ellipse cx="82" cy="93" rx="5.5" ry="3.2" fill="#FF4D4D" opacity="0.35" />
      <Face face={shownFace} still={reduced} />
      <Gear station={brigade} />
    </svg>
  );
}
