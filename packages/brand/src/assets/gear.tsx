/** The five stations of the brigade, from `design/brigade.md`. Anything else is a custom station. */
export const STATIONS = ["chief-of-staff", "architect", "developer", "devops", "ciso"] as const;
export type BrigadeStation = (typeof STATIONS)[number];

/** Each station's color and resting face (`design/brigade.md`). */
export const STATION_COLOR: Record<BrigadeStation, string> = {
  "chief-of-staff": "#5CE1E6",
  architect: "#7FA6FF",
  developer: "#FF9A3D",
  devops: "#A9B4CC",
  ciso: "#6EE7B7",
};

/** The face a station wears when it is idle after handing off. */
export const STATION_RESTING_FACE = {
  "chief-of-staff": "neutral",
  architect: "curious",
  developer: "focused",
  devops: "neutral",
  ciso: "focused",
} as const;

/** The color of a custom station (such as `qa`) until the kit adds one: a neutral. */
export const CUSTOM_STATION_COLOR = "#BFB2A8";

/** Whether `station` is one of the five the kit draws gear for. */
export function isBrigadeStation(station: string | undefined): station is BrigadeStation {
  return STATIONS.includes(station as BrigadeStation);
}

const PAPER = "#F5EDE6";

/** The accessory of a station, from `design/brand/brigade`. A custom station has none. */
export function Gear({ station }: { station: BrigadeStation | undefined }) {
  switch (station) {
    case "chief-of-staff": {
      const c = STATION_COLOR["chief-of-staff"];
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
    case "architect":
      return (
        <g data-gear="glasses-pencil">
          <g fill="none" stroke={PAPER} strokeWidth="3">
            <circle cx="48" cy="83" r="10" />
            <circle cx="72" cy="83" r="10" />
            <path d="M58 83 L62 83" />
          </g>
          <g transform="rotate(30 112 70)">
            <rect x="107" y="44" width="9" height="46" rx="2" fill={STATION_COLOR.architect} />
            <path d="M107 90 L116 90 L111.5 100 Z" fill={PAPER} />
          </g>
        </g>
      );
    case "developer":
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
    case "devops":
      return (
        <g data-gear="wrench" transform="rotate(-35 112 100)">
          <rect x="108" y="84" width="9" height="40" rx="4" fill={STATION_COLOR.devops} />
          <path
            d="M102 74 a11 11 0 1 0 21 0 l-5 0 l0 7 l-11 0 l0 -7 Z"
            fill={STATION_COLOR.devops}
          />
        </g>
      );
    case "ciso":
      return (
        <g data-gear="shield">
          <path
            d="M60 100 L78 106 L78 116 C78 125 70 130 60 133 C50 130 42 125 42 116 L42 106 Z"
            fill={STATION_COLOR.ciso}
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
