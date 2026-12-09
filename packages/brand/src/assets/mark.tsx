import type { CSSProperties } from "react";
import { useReducedMotion } from "../motion.ts";

export interface FogonMarkProps {
  /** Flicker the flame. Only the welcome screen and the `shipped` moment set it; it is static elsewhere. */
  animated?: boolean;
  /** The width in px. */
  size?: number;
}

/** The Fogón mark (`design/brand/logo/fogon-mark.svg`): the flame with the prompt on it. */
export function FogonMark({ animated = false, size = 32 }: FogonMarkProps) {
  const reduced = useReducedMotion();
  const live = animated && !reduced;
  const still: CSSProperties | undefined = live ? undefined : { animationName: "none" };
  return (
    <svg
      xmlns="http://www.w3.org/2000/svg"
      className="fe fe-mark"
      width={size}
      height={Math.round((size * 124) / 120)}
      viewBox="0 0 120 124"
      role="img"
      aria-label="Fogón"
      data-mark=""
      data-animated={live ? "true" : "false"}
    >
      <g className="fe-bd" style={still}>
        <path
          d="M60 116 C37 116 21 100 21 79 C21 64 30 54 42 50 L78 50 C90 54 99 64 99 79 C99 100 83 116 60 116 Z"
          fill="#FF6B2C"
        />
      </g>
      <path
        className="fe-t fe-t2"
        style={still}
        d="M28 74 C24 58 27 44 33 31 C40 43 50 53 52 68 Z"
        fill="#FF6B2C"
      />
      <path
        className="fe-t"
        style={still}
        d="M40 72 C42 46 51 23 63 4 C70 23 82 42 82 72 Z"
        fill="#FF6B2C"
      />
      <path
        className="fe-t fe-t3"
        style={still}
        d="M70 72 C73 54 81 41 92 27 C97 45 97 60 92 74 Z"
        fill="#FF6B2C"
      />
      <path
        d="M60 111 C44 111 33 100 33 86 C33 77 38 70 45 66 L75 66 C82 70 87 77 87 86 C87 100 76 111 60 111 Z"
        fill="#FF9A3D"
      />
      <path
        className="fe-t fe-t2"
        style={still}
        d="M45 78 C47 62 54 49 63 38 C69 51 76 62 77 78 Z"
        fill="#FF9A3D"
      />
      <path
        d="M60 107 C51 107 45 101 45 93 C45 86 50 80 56 75 C58 82 64 85 69 89 C72 92 75 96 75 99 C75 104 68 107 60 107 Z"
        fill="#FFD166"
      />
      <polyline
        points="44,78 54,88 44,98"
        fill="none"
        stroke="#14110F"
        strokeWidth="7"
        strokeLinecap="round"
        strokeLinejoin="round"
      />
      <line
        x1="61"
        y1="98"
        x2="77"
        y2="98"
        stroke="#14110F"
        strokeWidth="7"
        strokeLinecap="round"
      />
    </svg>
  );
}
