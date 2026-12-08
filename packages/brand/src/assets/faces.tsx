import type { ReactNode } from "react";

/** The six faces of Ember, from `design/brand/ember`. */
export const FACES = ["neutral", "curious", "focused", "happy", "sleepy", "worried"] as const;
export type EmberFace = (typeof FACES)[number];

/** The body colors: the lit palette, and the dim one the kit draws for the sleepy face. */
export interface BodyPalette {
  outer: string;
  mid: string;
  core: string;
  hands: string;
}

const LIT: BodyPalette = { outer: "#FF6B2C", mid: "#FF9A3D", core: "#FFD166", hands: "#FF9A3D" };
const DIM: BodyPalette = { outer: "#B9481E", mid: "#D9692B", core: "#F0A54A", hands: "#C8551F" };

/** The palette each face is drawn with (sleepy is the "dim colors" of the idle state). */
export function paletteFor(face: EmberFace): BodyPalette {
  return face === "sleepy" ? DIM : LIT;
}

const INK = "#14110F";
const SPARKLE = "#FFF8EE";

/** The eyes sit in a group the blink keyframes can squash. */
function Eyes({ children, still }: { children: ReactNode; still: boolean }) {
  return (
    <g className="fe-eye" style={still ? { animationName: "none" } : undefined}>
      {children}
    </g>
  );
}

/** The expression drawn over the body and its cheeks, one per face. */
export function Face({ face, still }: { face: EmberFace; still: boolean }) {
  switch (face) {
    case "neutral":
      return (
        <>
          <Eyes still={still}>
            <ellipse cx="48" cy="83" rx="5" ry="7" fill={INK} />
            <ellipse cx="72" cy="83" rx="5" ry="7" fill={INK} />
            <circle cx="46.5" cy="80.5" r="1.8" fill={SPARKLE} />
            <circle cx="70.5" cy="80.5" r="1.8" fill={SPARKLE} />
          </Eyes>
          <path
            d="M55 96 Q60 100 65 96"
            fill="none"
            stroke={INK}
            strokeWidth="3"
            strokeLinecap="round"
          />
        </>
      );
    case "curious":
      return (
        <>
          <Eyes still={still}>
            <ellipse cx="49" cy="81" rx="5" ry="7" fill={INK} />
            <ellipse cx="73" cy="81" rx="5" ry="7" fill={INK} />
            <circle cx="50" cy="77.5" r="2" fill={SPARKLE} />
            <circle cx="74" cy="77.5" r="2" fill={SPARKLE} />
          </Eyes>
          <circle cx="60" cy="98" r="3.2" fill={INK} />
        </>
      );
    case "focused":
      return (
        <>
          <Eyes still={still}>
            <ellipse cx="48" cy="85" rx="5" ry="5" fill={INK} />
            <ellipse cx="72" cy="85" rx="5" ry="5" fill={INK} />
            <circle cx="46.8" cy="83.5" r="1.5" fill={SPARKLE} />
            <circle cx="70.8" cy="83.5" r="1.5" fill={SPARKLE} />
          </Eyes>
          <path d="M41 80 L55 81" stroke="#FF6B2C" strokeWidth="4" strokeLinecap="round" />
          <path d="M65 81 L79 80" stroke="#FF6B2C" strokeWidth="4" strokeLinecap="round" />
          <path d="M56 97 L64 97" stroke={INK} strokeWidth="3" strokeLinecap="round" />
        </>
      );
    case "happy":
      return (
        <>
          <path
            d="M42 85 Q48 77 54 85"
            fill="none"
            stroke={INK}
            strokeWidth="3.5"
            strokeLinecap="round"
          />
          <path
            d="M66 85 Q72 77 78 85"
            fill="none"
            stroke={INK}
            strokeWidth="3.5"
            strokeLinecap="round"
          />
          <path d="M52 93 Q60 104 68 93 Z" fill={INK} />
          <path
            d="M56 97 Q60 100 64 97"
            fill="none"
            stroke="#FF5A5F"
            strokeWidth="2.5"
            strokeLinecap="round"
          />
        </>
      );
    case "sleepy":
      return (
        <>
          <path
            d="M42 84 Q48 89 54 84"
            fill="none"
            stroke={INK}
            strokeWidth="3.5"
            strokeLinecap="round"
          />
          <path
            d="M66 84 Q72 89 78 84"
            fill="none"
            stroke={INK}
            strokeWidth="3.5"
            strokeLinecap="round"
          />
          <ellipse cx="60" cy="98" rx="3" ry="2" fill={INK} />
          {/* The kit's "z z" drawn as outlines, so no font is needed. */}
          <path
            d="M88 29 H96 L88 40 H96"
            fill="none"
            stroke="#BFB2A8"
            strokeWidth="2.4"
            strokeLinecap="round"
            strokeLinejoin="round"
          />
          <path
            d="M98 19 H104 L98 27 H104"
            fill="none"
            stroke="#BFB2A8"
            strokeWidth="2"
            strokeLinecap="round"
            strokeLinejoin="round"
          />
        </>
      );
    case "worried":
      return (
        <>
          <Eyes still={still}>
            <ellipse cx="48" cy="85" rx="4.5" ry="6" fill={INK} />
            <ellipse cx="72" cy="85" rx="4.5" ry="6" fill={INK} />
          </Eyes>
          <path d="M41 78 L54 75" stroke={INK} strokeWidth="3" strokeLinecap="round" />
          <path d="M66 75 L79 78" stroke={INK} strokeWidth="3" strokeLinecap="round" />
          <path
            d="M53 100 Q56.5 96 60 100 Q63.5 104 67 100"
            fill="none"
            stroke={INK}
            strokeWidth="3"
            strokeLinecap="round"
          />
          <path
            d="M86 66 C88 70 90 72 90 75 C90 78 86 78 86 75 C86 72 86 70 86 66 Z"
            fill="#9AD7FF"
          />
        </>
      );
  }
}
