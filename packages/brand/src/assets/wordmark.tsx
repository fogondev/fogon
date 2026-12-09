export interface WordmarkProps {
  /** The width in px. */
  size?: number;
}

/** Horizontal pitch of the letters: JetBrains Mono's advance at 160 px (96) minus the kit's letter-spacing. */
const PITCH = 89.6;
const HALF = 48;
const centers = [0, 1, 2, 3, 4].map((index) => index * PITCH + HALF);
const [f = 0, o1 = 0, g = 0, o2 = 0, n = 0] = centers;

function bowl(cx: number) {
  return `M${cx - 28} 119 a28 31 0 1 0 56 0 a28 31 0 1 0 -56 0`;
}

/**
 * The "fogón" wordmark, drawn as outlines: it has no `<text>` and names no font, so it renders the same
 * everywhere. The letters take the surrounding text color; the accent is Ember orange.
 *
 * The letter shapes are geometric strokes in the weight of the kit's ExtraBold, not the font's own contours.
 */
export function Wordmark({ size = 116 }: WordmarkProps) {
  return (
    <svg
      xmlns="http://www.w3.org/2000/svg"
      className="fe-wordmark"
      width={size}
      height={Math.round((size * 200) / 464)}
      viewBox="0 0 464 200"
      role="img"
      aria-label="fogón"
      data-wordmark=""
    >
      <g fill="none" stroke="currentColor" strokeWidth="24" strokeLinejoin="round">
        <path
          d={`M${f - 4} 163 V80 Q${f - 4} 52 ${f + 24} 52 H${f + 36} M${f - 28} 88 H${f + 24}`}
        />
        <path d={bowl(o1)} />
        <path d={bowl(g)} />
        <path d={`M${g + 28} 82 V166 Q${g + 28} 188 ${g} 188 Q${g - 18} 188 ${g - 26} 178`} />
        <path d={bowl(o2)} />
        <path
          d={`M${n - 28} 163 V76 M${n - 28} 104 Q${n - 28} 78 ${n} 78 Q${n + 28} 78 ${n + 28} 108 V163`}
        />
      </g>
      <path
        transform="translate(316.8 62.2) scale(0.880) translate(-12 -40)"
        d="M12 0 C16 10 26 16 26 27 C26 35 20 40 13 40 C6 40 0 35 0 28 C0 22 3 18 6 15 C7 20 9 23 12 24 C10 16 10 8 12 0 Z"
        fill="#FF6B2C"
      />
    </svg>
  );
}
