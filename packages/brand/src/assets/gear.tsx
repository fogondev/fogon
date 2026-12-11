/** The perspectives the kit draws gear for: the agent and the skills with an accessory. Anything else has none. */
export const GEAR_PERSPECTIVES = [
  "agent",
  "security",
  "architecture",
  "infra",
  "frontend",
  "backend",
] as const;
export type GearPerspective = (typeof GEAR_PERSPECTIVES)[number];

/** Each perspective's colour (`design/tokens.json`, `perspective.*`); frontend and backend share one. */
export const PERSPECTIVE_COLOR: Record<GearPerspective, string> = {
  agent: "#5CE1E6",
  architecture: "#7FA6FF",
  frontend: "#FF9A3D",
  backend: "#FF9A3D",
  infra: "#A9B4CC",
  security: "#6EE7B7",
};

/** The face a perspective wears when it rests. */
export const PERSPECTIVE_RESTING_FACE = {
  agent: "neutral",
  architecture: "curious",
  frontend: "focused",
  backend: "focused",
  infra: "neutral",
  security: "focused",
} as const;

/** The colour of a perspective with no gear (such as `qa`) until the kit adds one: a neutral. */
export const NEUTRAL_PERSPECTIVE_COLOR = "#BFB2A8";

/** Whether `perspective` is one the kit draws gear for. */
export function isGearPerspective(perspective: string | undefined): perspective is GearPerspective {
  return GEAR_PERSPECTIVES.includes(perspective as GearPerspective);
}

const PAPER = "#F5EDE6";

/** The accessory of a perspective. One with no gear has none. */
export function Gear({ perspective }: { perspective: GearPerspective | undefined }) {
  switch (perspective) {
    case "agent": {
      const c = PERSPECTIVE_COLOR.agent;
      return (
        <g data-gear="headset">
          <path
            d="M28 80 Q28 46 60 46 Q92 46 92 80"
            fill="none"
            stroke={c}
            strokeWidth="5"
            strokeLinecap="round"
          />
          <rect x="20" y="74" width="14" height="20" rx="6" fill={c} />
          <rect x="86" y="74" width="14" height="20" rx="6" fill={c} />
          <path
            d="M93 92 Q95 104 76 106"
            fill="none"
            stroke={c}
            strokeWidth="4"
            strokeLinecap="round"
          />
        </g>
      );
    }
    case "architecture":
      return (
        <g data-gear="glasses-pencil">
          <g fill="none" stroke={PAPER} strokeWidth="3">
            <circle cx="48" cy="83" r="10" />
            <circle cx="72" cy="83" r="10" />
            <path d="M58 83 L62 83" />
          </g>
          <g transform="rotate(30 112 70)">
            <rect
              x="107"
              y="44"
              width="9"
              height="46"
              rx="2"
              fill={PERSPECTIVE_COLOR.architecture}
            />
            <path d="M107 90 L116 90 L111.5 100 Z" fill={PAPER} />
          </g>
        </g>
      );
    case "frontend":
    case "backend":
      return (
        <g data-gear="laptop">
          <rect x="30" y="104" width="60" height="24" rx="4" fill="#2B231E" />
          <rect x="22" y="126" width="76" height="6" rx="3" fill="#4A3D35" />
          <path
            d="M52 112 L47 116 L52 120 M68 112 L73 116 L68 120"
            fill="none"
            stroke="#FFD166"
            strokeWidth="2.5"
            strokeLinecap="round"
            strokeLinejoin="round"
          />
        </g>
      );
    case "infra":
      return (
        <g data-gear="wrench" transform="rotate(-35 112 100)">
          <rect x="108" y="84" width="9" height="40" rx="4" fill={PERSPECTIVE_COLOR.infra} />
          <path
            d="M102 74 a11 11 0 1 0 21 0 l-5 0 l0 7 l-11 0 l0 -7 Z"
            fill={PERSPECTIVE_COLOR.infra}
          />
        </g>
      );
    case "security":
      return (
        <g data-gear="shield">
          <path
            d="M60 100 L78 106 L78 116 C78 125 70 130 60 133 C50 130 42 125 42 116 L42 106 Z"
            fill={PERSPECTIVE_COLOR.security}
          />
          <path
            d="M52 117 L58 123 L69 111"
            fill="none"
            stroke="#14110F"
            strokeWidth="4"
            strokeLinecap="round"
            strokeLinejoin="round"
          />
        </g>
      );
    default:
      return null;
  }
}
