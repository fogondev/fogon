import type { ReactNode } from "react";
import type { Accessory, CharacterFace } from "./perspectives.ts";

/*
 * The pieces of a station's character, drawn in Ember V2's coordinates (the flame spans x 21–99, y 4–116; the hands
 * float at (12, 96) and (108, 96)). Andrew's EmberV2, EmberStates and character boards are the source
 * of every path, colour and position that exists there; QA's magnifier, the check's probe thermometer, the waiting
 * ticket and the failed state's × eyes are new, in the same construction.
 */

/** How much of the character is drawn: a glyph up to 28 px, compact up to 55 px, full from 56 px. */
export type CharacterDetail = "glyph" | "compact" | "full";

/** The body colours: lit fire, dim embers (idle), ash (failed) and gold (done). */
export type BodyKind = "fire" | "embers" | "ash" | "gold";

interface Palette {
  outer: string;
  mid: string;
  core: string;
  hands: string;
}

const PALETTES: Readonly<Record<BodyKind, Palette>> = {
  fire: { outer: "#FF6B2C", mid: "#FF9A3D", core: "#FFD166", hands: "#FF9A3D" },
  embers: { outer: "#B9481E", mid: "#D9692B", core: "#F0A54A", hands: "#C8551F" },
  ash: { outer: "#6F574C", mid: "#8C6A5A", core: "#A98C7A", hands: "#7A6157" },
  gold: { outer: "#FF9F1A", mid: "#FFB020", core: "#FFE08A", hands: "#FFC857" },
};

const INK = "#14110F";
const SPARKLE = "#FFF8EE";
const PAPER = "#F5EDE6";
const PAPER_EDGE = "#CDBFAE";
const SPARK = "#FFC857";
const SPARK_HOT = "#FFB020";
const SWEAT = "#9AD7FF";
const SMOKE = "#6B625C";
const BLUSH = "#FF4D4D";
const WOOD = "#5A4B42";

/** The square frame of each level of detail: tighter as the character gets smaller, so the flame fills the box. */
export const FRAMES: Readonly<Record<CharacterDetail, string>> = {
  glyph: "-4 0 128 128",
  compact: "-5 -2 129 129",
  full: "-14 -14 148 148",
};

/** Ember V2's flame (`design/brand/ember`), shared with the mascot. */
export const BODY = {
  outer:
    "M60 116 C37 116 21 100 21 79 C21 64 30 54 42 50 L78 50 C90 54 99 64 99 79 C99 100 83 116 60 116 Z",
  tongueLeft: "M28 74 C24 58 27 44 33 31 C40 43 50 53 52 68 Z",
  tongueCentre: "M40 72 C42 46 51 23 63 4 C70 23 82 42 82 72 Z",
  tongueRight: "M70 72 C73 54 81 41 92 27 C97 45 97 60 92 74 Z",
  mid: "M60 111 C44 111 33 100 33 86 C33 77 38 70 45 66 L75 66 C82 70 87 77 87 86 C87 100 76 111 60 111 Z",
  midTongue: "M45 78 C47 62 54 49 63 38 C69 51 76 62 77 78 Z",
  core: "M60 107 C51 107 45 101 45 93 C45 86 50 80 56 75 C58 82 64 85 69 89 C72 92 75 96 75 99 C75 104 68 107 60 107 Z",
} as const;

/** The flame: brasa, its three tongues, the flame body, its inner tongue and the core. */
export function Body({ kind }: { kind: BodyKind }) {
  const p = PALETTES[kind];
  return (
    <g data-part="body">
      <path className="rc-bd" d={BODY.outer} fill={p.outer} />
      <path className="rc-t rc-t2" d={BODY.tongueLeft} fill={p.outer} />
      <path className="rc-t" d={BODY.tongueCentre} fill={p.outer} />
      <path className="rc-t rc-t3" d={BODY.tongueRight} fill={p.outer} />
      <path d={BODY.mid} fill={p.mid} />
      <path className="rc-t rc-t2" d={BODY.midTongue} fill={p.mid} />
      <path d={BODY.core} fill={p.core} />
    </g>
  );
}

/** The blush under the eyes; ash has none. */
export function Cheeks({ kind }: { kind: BodyKind }) {
  if (kind === "ash") {
    return null;
  }
  const opacity = kind === "embers" ? 0.22 : 0.35;
  return (
    <g data-part="cheeks" fill={BLUSH} opacity={opacity}>
      <ellipse cx="38" cy="93" rx="5.5" ry="3.2" />
      <ellipse cx="82" cy="93" rx="5.5" ry="3.2" />
    </g>
  );
}

/** The colour of the lowered lids of the focused face: the body's own outer colour. */
export function lidColor(kind: BodyKind): string {
  return PALETTES[kind].outer;
}

/** The hands' colour. */
export function handColor(kind: BodyKind): string {
  return PALETTES[kind].hands;
}

const round = { fill: "none", strokeLinecap: "round", strokeLinejoin: "round" } as const;

/**
 * The face. A glyph scales it up 1.3× around its centre and thickens its strokes, and drops the highlights and the
 * small brows, so two eyes and a mouth still read at 20–28 px.
 */
export function Face({
  face,
  detail,
  lid,
}: {
  face: CharacterFace;
  detail: CharacterDetail;
  lid: string;
}) {
  const glyph = detail === "glyph";
  const compact = detail === "compact";
  const w = (width: number) => (glyph ? width * 1.5 : compact ? width * 1.2 : width);
  const sparkle = !glyph;
  let eyes: ReactNode;
  let rest: ReactNode = null;
  switch (face) {
    case "neutral":
      eyes = (
        <>
          <ellipse cx="48" cy="83" rx="5" ry="7" fill={INK} />
          <ellipse cx="72" cy="83" rx="5" ry="7" fill={INK} />
          {sparkle && <circle cx="46.5" cy="80.5" r="1.8" fill={SPARKLE} />}
          {sparkle && <circle cx="70.5" cy="80.5" r="1.8" fill={SPARKLE} />}
        </>
      );
      rest = <path d="M55 96 Q60 100 65 96" {...round} stroke={INK} strokeWidth={w(3)} />;
      break;
    case "focused":
      eyes = (
        <>
          <ellipse cx="48" cy="85" rx="5" ry="5" fill={INK} />
          <ellipse cx="72" cy="85" rx="5" ry="5" fill={INK} />
          {sparkle && <circle cx="46.8" cy="83.5" r="1.5" fill={SPARKLE} />}
          {sparkle && <circle cx="70.8" cy="83.5" r="1.5" fill={SPARKLE} />}
        </>
      );
      rest = (
        <>
          {/* Lowered lids in the body's colour: the look of someone reading code. */}
          <path d="M41 80 L55 81" {...round} stroke={lid} strokeWidth={w(4)} />
          <path d="M65 81 L79 80" {...round} stroke={lid} strokeWidth={w(4)} />
          <path d="M56 97 L64 97" {...round} stroke={INK} strokeWidth={w(3)} />
        </>
      );
      break;
    case "curious":
      eyes = (
        <>
          <ellipse cx="49" cy="81" rx="5" ry="7" fill={INK} />
          <ellipse cx="73" cy="81" rx="5" ry="7" fill={INK} />
          {sparkle && <circle cx="50" cy="77.5" r="2" fill={SPARKLE} />}
          {sparkle && <circle cx="74" cy="77.5" r="2" fill={SPARKLE} />}
        </>
      );
      rest = <circle cx="60" cy="98" r={glyph ? 4 : 3.2} fill={INK} />;
      break;
    case "proud":
      eyes = (
        <>
          <path d="M42 85 Q48 77 54 85" {...round} stroke={INK} strokeWidth={w(3.5)} />
          <path d="M66 85 Q72 77 78 85" {...round} stroke={INK} strokeWidth={w(3.5)} />
        </>
      );
      rest = (
        <>
          <path d="M52 93 Q60 104 68 93 Z" fill={INK} />
          {sparkle && (
            <path d="M56 97 Q60 100 64 97" {...round} stroke="#FF5A5F" strokeWidth="2.5" />
          )}
        </>
      );
      break;
    case "sleepy":
      eyes = (
        <>
          <path d="M42 84 Q48 89 54 84" {...round} stroke={INK} strokeWidth={w(3.5)} />
          <path d="M66 84 Q72 89 78 84" {...round} stroke={INK} strokeWidth={w(3.5)} />
        </>
      );
      rest = <ellipse cx="60" cy="98" rx="3" ry="2" fill={INK} />;
      break;
    case "worried":
      eyes = (
        <>
          <ellipse cx="48" cy="85" rx="4.5" ry="6" fill={INK} />
          <ellipse cx="72" cy="85" rx="4.5" ry="6" fill={INK} />
          {sparkle && <circle cx="46.8" cy="83" r="1.5" fill={SPARKLE} />}
          {sparkle && <circle cx="70.8" cy="83" r="1.5" fill={SPARKLE} />}
        </>
      );
      rest = (
        <>
          <path d="M41 78 L54 75" {...round} stroke={INK} strokeWidth={w(3)} />
          <path d="M66 75 L79 78" {...round} stroke={INK} strokeWidth={w(3)} />
          <path
            d="M53 100 Q56.5 96 60 100 Q63.5 104 67 100"
            {...round}
            stroke={INK}
            strokeWidth={w(3)}
          />
        </>
      );
      break;
    case "dazed":
      eyes = (
        <>
          <path d="M43 79 L53 89 M53 79 L43 89" {...round} stroke={INK} strokeWidth={w(3.5)} />
          <path d="M67 79 L77 89 M77 79 L67 89" {...round} stroke={INK} strokeWidth={w(3.5)} />
        </>
      );
      rest = (
        <path d="M52 100 Q56 96 60 100 Q64 104 68 100" {...round} stroke={INK} strokeWidth={w(3)} />
      );
      break;
  }
  return (
    <g
      transform={
        glyph
          ? "translate(60 90) scale(1.3) translate(-60 -90)"
          : compact
            ? "translate(60 90) scale(1.15) translate(-60 -90)"
            : undefined
      }
    >
      <g data-part="eyes" className="rc-eye">
        {eyes}
      </g>
      {rest}
    </g>
  );
}

/**
 * What a station wears: drawn over the flame. Held accessories (QA's magnifier, the architecture pencil, the infra
 * wrench) are drawn by {@link Held} in the right hand from compact detail up, and on their own in a glyph.
 */
export function Worn({
  accessory,
  detail,
  needle,
}: {
  accessory: Accessory;
  detail: CharacterDetail;
  /** The CI gate's needle angle (`needleAngle`). */
  needle: number;
}) {
  const glyph = detail === "glyph";
  switch (accessory) {
    case "headset":
      return (
        <g data-accessory="headset">
          <path
            d="M28 80 Q28 46 60 46 Q92 46 92 80"
            {...round}
            stroke="currentColor"
            strokeWidth={glyph ? 7 : 5}
          />
          {glyph ? (
            <>
              <rect x="17" y="72" width="17" height="23" rx="7" fill="currentColor" />
              <rect x="86" y="72" width="17" height="23" rx="7" fill="currentColor" />
              <path d="M95 93 Q97 107 77 109" {...round} stroke="currentColor" strokeWidth="5.5" />
            </>
          ) : (
            <>
              <rect x="20" y="74" width="14" height="20" rx="6" fill="currentColor" />
              <rect x="86" y="74" width="14" height="20" rx="6" fill="currentColor" />
              <path d="M93 92 Q95 104 76 106" {...round} stroke="currentColor" strokeWidth="4" />
              <circle cx="75" cy="106" r="3.6" fill="currentColor" />
            </>
          )}
        </g>
      );
    case "laptop":
      return (
        <g data-accessory="laptop">
          {detail !== "full" ? (
            <>
              <rect x="28" y="100" width="64" height="21" rx="4" fill="#2B231E" />
              <rect x="20" y="118" width="80" height="7" rx="3.5" fill="#4A3D35" />
              <path
                d="M53 106 L47 110.5 L53 115 M67 106 L73 110.5 L67 115"
                {...round}
                stroke="#FFD166"
                strokeWidth={glyph ? 3.5 : 3}
              />
            </>
          ) : (
            <>
              <rect x="30" y="104" width="60" height="24" rx="4" fill="#2B231E" />
              <rect x="22" y="126" width="76" height="6" rx="3" fill="#4A3D35" />
              <path
                d="M52 112 L47 116 L52 120 M68 112 L73 116 L68 120"
                {...round}
                stroke="#FFD166"
                strokeWidth="2.5"
              />
            </>
          )}
        </g>
      );
    case "thermometer":
      return <Thermometer detail={detail} needle={needle} />;
    case "glasses-pencil":
      return (
        <g data-accessory="glasses-pencil">
          <g fill="none" stroke={PAPER} strokeWidth={glyph ? 4 : 3}>
            <circle cx="48" cy="83" r="10" />
            <circle cx="72" cy="83" r="10" />
            <path d="M58 83 L62 83" />
          </g>
          {glyph && <Pencil glyph />}
        </g>
      );
    case "shield":
      return (
        <g data-accessory="shield">
          <g transform={detail === "full" ? undefined : "translate(0 -6)"}>
            <path
              d="M60 100 L78 106 L78 116 C78 125 70 130 60 133 C50 130 42 125 42 116 L42 106 Z"
              fill="currentColor"
            />
            <path d="M52 117 L58 123 L69 111" {...round} stroke={INK} strokeWidth={glyph ? 5 : 4} />
          </g>
        </g>
      );
    case "magnifier":
      return glyph ? <Magnifier glyph /> : null;
    case "wrench":
      return glyph ? <Wrench glyph /> : null;
  }
}

/** The accessories held in the right hand (compact and full detail). */
export function Held({ accessory }: { accessory: Accessory | null }) {
  switch (accessory) {
    case "magnifier":
      return <Magnifier />;
    case "glasses-pencil":
      return <Pencil />;
    case "wrench":
      return <Wrench />;
    default:
      return null;
  }
}

/** QA's magnifier: a lens ring in the perspective colour with a check inside, the handle into the right hand. */
function Magnifier({ glyph = false }: { glyph?: boolean }) {
  const [cx, cy, r] = glyph ? [94, 80, 15] : [94, 70, 15];
  return (
    <g data-accessory="magnifier">
      <path
        d={glyph ? "M105 91 L116 102" : "M102.5 82.5 L109 93"}
        {...round}
        stroke={WOOD}
        strokeWidth={glyph ? 7 : 6.5}
      />
      <circle cx={cx} cy={cy} r={r} fill="currentColor" fillOpacity="0.28" />
      <circle
        cx={cx}
        cy={cy}
        r={r}
        fill="none"
        stroke="currentColor"
        strokeWidth={glyph ? 6.5 : 5}
      />
      {!glyph && (
        <path
          d="M89 70 Q92 66.5 96.5 66"
          {...round}
          stroke={SPARKLE}
          strokeWidth="2"
          opacity="0.8"
        />
      )}
      <path
        d={glyph ? "M87 80.5 L92 85.5 L101 75.5" : "M87.5 70.5 L92 75 L100.5 65.5"}
        {...round}
        stroke={INK}
        strokeWidth={glyph ? 4.5 : 3.5}
      />
    </g>
  );
}

/** The architecture perspective's pencil, held tip down; inside the frame at every size (it was clipped before). */
function Pencil({ glyph = false }: { glyph?: boolean }) {
  return (
    <g
      data-part="pencil"
      transform={glyph ? "rotate(18 103 86) translate(-5 -4)" : "rotate(15 108 92)"}
    >
      <rect x="104" y="44" width="8" height="38" rx="2" fill="currentColor" />
      <rect x="104" y="42" width="8" height="6" rx="2" fill="#F2A7A0" />
      <path d="M104 82 L112 82 L108 92 Z" fill={PAPER} />
      <path d="M106.6 88.5 L109.4 88.5 L108 92 Z" fill={INK} />
    </g>
  );
}

/** The infra perspective's wrench, in the right hand. */
function Wrench({ glyph = false }: { glyph?: boolean }) {
  return (
    <g data-accessory="wrench">
      <g transform={glyph ? "translate(-5 -2) rotate(-30 108 98)" : "rotate(-30 108 98)"}>
        <rect x="104" y="82" width="9" height="36" rx="4" fill="currentColor" />
        <path d="M98 72 a11 11 0 1 0 21 0 l-5 0 l0 7 l-11 0 l0 -7 Z" fill="currentColor" />
      </g>
    </g>
  );
}

/**
 * The CI gate's probe thermometer, stuck in front of it: a big kitchen dial (the "is it done?" check) with ticks, a
 * red "done" zone and a needle whose angle says the state (see `needleAngle`; it wobbles while cooking), on a
 * short probe planted in the ground. Centred low, like a gauge on a machine; never in a hand.
 */
function Thermometer({ detail, needle }: { detail: CharacterDetail; needle: number }) {
  const glyph = detail === "glyph";
  // Below the mouth: the dial's top stays under it at every size.
  const [cx, cy, r] =
    detail === "glyph" ? [60, 115.5, 12.5] : detail === "compact" ? [60, 113.5, 13] : [60, 116, 14];
  const face = glyph ? 9 : 10;
  return (
    <g data-accessory="thermometer">
      {detail === "full" && (
        <path
          d={`M${cx} ${cy + r - 1} L${cx} ${cy + r + 3}`}
          {...round}
          stroke="currentColor"
          strokeWidth="3.5"
        />
      )}
      <circle cx={cx} cy={cy} r={r} fill="currentColor" />
      <circle cx={cx} cy={cy} r={face} fill={PAPER} />
      {/* The "done" zone, top right of the dial. */}
      <path
        d={`M${cx + face * 0.26} ${cy - face * 0.72} A${face * 0.76} ${face * 0.76} 0 0 1 ${cx + face * 0.72} ${cy - face * 0.24}`}
        {...round}
        stroke="#FF6B2C"
        strokeWidth={glyph ? 3.2 : 2.6}
      />
      {!glyph && (
        <g stroke={INK} strokeWidth="1.6" strokeLinecap="round" opacity="0.55">
          <path d={`M${cx - 8} ${cy} L${cx - 6} ${cy}`} />
          <path d={`M${cx} ${cy - 8} L${cx} ${cy - 6}`} />
          <path d={`M${cx - 5.7} ${cy - 5.7} L${cx - 4.3} ${cy - 4.3}`} />
        </g>
      )}
      <g data-part="needle" transform={`rotate(${needle} ${cx} ${cy})`}>
        <path
          className="rc-needle"
          d={`M${cx} ${cy + 1.5} L${cx} ${cy - (glyph ? 7 : 8)}`}
          {...round}
          stroke={INK}
          strokeWidth={glyph ? 3.6 : 2.4}
        />
      </g>
      <circle cx={cx} cy={cy} r={glyph ? 2.6 : 2} fill={INK} />
    </g>
  );
}

/** The CI gate's needle, in degrees from straight up: at rest when idle, in the done zone when done. */
export function needleAngle(state: string): number {
  switch (state) {
    case "idle":
      return -120;
    case "cooking":
      return -10;
    case "waiting":
      return 30;
    case "done":
      return 48;
    case "blocked":
      return -40;
    case "failed":
      return 125;
    default:
      return -60;
  }
}

/** The ticket of whatever waits on the human, held up in the left hand. */
export function Ticket({ detail }: { detail: CharacterDetail }) {
  const full = detail === "full";
  return (
    <g data-extra="ticket" transform="rotate(-8 12 82)">
      <rect
        x="0"
        y="56"
        width="24"
        height="31"
        rx="3"
        fill={PAPER}
        stroke={PAPER_EDGE}
        strokeWidth="1.2"
      />
      <path d="M4 64 L20 64" {...round} stroke={INK} strokeWidth="2.8" />
      <path d="M4 71 L16 71" {...round} stroke="#8A7D73" strokeWidth="2" />
      {full && <path d="M4 77 L13 77" {...round} stroke="#8A7D73" strokeWidth="2" />}
      <circle cx="19" cy="77" r="2.6" fill="#FF6B2C" />
    </g>
  );
}

/** Sparks that rise off a cooking flame: two in compact, four in full. */
export function Sparks({ detail }: { detail: CharacterDetail }) {
  const sparks =
    detail === "full"
      ? [
          { cx: 22, cy: 40, r: 3.2, delay: "0s" },
          { cx: 99, cy: 22, r: 2.6, delay: "0.4s" },
          { cx: 110, cy: 52, r: 3, delay: "0.8s" },
          { cx: 10, cy: 64, r: 2.4, delay: "0.2s" },
        ]
      : [
          { cx: 24, cy: 38, r: 3.6, delay: "0s" },
          { cx: 101, cy: 26, r: 3.2, delay: "0.9s" },
        ];
  return (
    <g data-extra="sparks" fill={SPARK}>
      {sparks.map((spark) => (
        <circle
          key={spark.delay}
          className="rc-sp"
          style={{ animationDelay: spark.delay }}
          cx={spark.cx}
          cy={spark.cy}
          r={spark.r}
        />
      ))}
    </g>
  );
}

/** Done's celebration: a burst of sparks around the head while it hops. */
export function Burst({ detail }: { detail: CharacterDetail }) {
  const sparks = [
    { cx: 30, cy: 30, r: 3.4, delay: "0s", fill: SPARK },
    { cx: 92, cy: 18, r: 3, delay: "0.25s", fill: SPARK_HOT },
    { cx: 60, cy: -4, r: 2.6, delay: "0.5s", fill: SPARK },
    { cx: 108, cy: 50, r: 3.2, delay: "0.15s", fill: SPARK },
    { cx: 12, cy: 58, r: 2.8, delay: "0.4s", fill: SPARK_HOT },
  ].slice(0, detail === "full" ? 5 : 3);
  return (
    <g data-extra="sparks">
      {sparks.map((spark) => (
        <circle
          key={spark.delay}
          className="rc-burst"
          style={{ animationDelay: spark.delay }}
          cx={spark.cx}
          cy={spark.cy}
          r={spark.r}
          fill={spark.fill}
        />
      ))}
    </g>
  );
}

/** The idle "z z", drawn as strokes so no font is needed. */
export function Snore() {
  return (
    <g
      data-extra="z"
      fill="none"
      stroke="var(--fogon-color-ink-faint, #9C8F85)"
      strokeLinecap="round"
      strokeLinejoin="round"
    >
      <path className="rc-z" d="M100 22 H108 L100 32 H108" strokeWidth="2.6" />
      <path
        className="rc-z"
        style={{ animationDelay: "0.8s" }}
        d="M111 7 H117 L111 15 H117"
        strokeWidth="2.2"
      />
    </g>
  );
}

/** Blocked's sweat drop, on the left of the head; bigger in a glyph, where it is the state's one extra. */
export function Sweat({ detail }: { detail: CharacterDetail }) {
  const scale = detail === "glyph" ? 2 : 1.6;
  return (
    <g data-extra="sweat" transform={`translate(30 62) scale(${scale}) translate(-30 -62)`}>
      <g className="rc-drip">
        <path
          d="M30 54 C28 58 26 60.5 26 63.5 C26 66.5 28 68 30 68 C32 68 34 66.5 34 63.5 C34 60.5 32 58 30 54 Z"
          fill={SWEAT}
        />
        <path d="M28.4 62.5 Q28.4 60.8 29.4 59.6" {...round} stroke={SPARKLE} strokeWidth="1.1" />
      </g>
    </g>
  );
}

/** Failed's smoke, rising off a flame that went out. */
export function Smoke() {
  return (
    <g data-extra="smoke" fill={SMOKE}>
      <circle className="rc-smoke" cx="48" cy="4" r="7" />
      <circle className="rc-smoke" style={{ animationDelay: "0.8s" }} cx="72" cy="-2" r="8.5" />
      <circle className="rc-smoke" style={{ animationDelay: "1.5s" }} cx="60" cy="-8" r="6" />
    </g>
  );
}
