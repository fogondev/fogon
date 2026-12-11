import type { StatusKey } from "@fogon/ui-tokens/status";
import {
  ChefHat,
  FlaskConical,
  GitPullRequest,
  Headset,
  Laptop,
  type LucideIcon,
  PencilRuler,
  ShieldCheck,
  Wrench,
} from "lucide-react";
import type { HTMLAttributes } from "react";
import { cn } from "./lib/cn.ts";
import { StatusDot } from "./status.tsx";

/**
 * The avatar sizes: 20, 24, 28, 32 and 40 px, the gear at 12, 14, 16, 18 and 22 px. Nothing smaller: an avatar
 * below 20 px stops reading. `lg` (32 px) is the size of a two-line row, where the gear's detail must show; `sm`
 * fits a table's 32 px row; `xs` sits inside a line of text.
 */
export type AvatarSize = "xs" | "sm" | "default" | "lg" | "xl";

/** Every size, smallest first (the gallery shows each). */
export const AVATAR_SIZES: readonly AvatarSize[] = ["xs", "sm", "default", "lg", "xl"];

const BOX: Record<AvatarSize, { box: string; icon: number; text: string }> = {
  xs: { box: "size-5", icon: 12, text: "text-label" },
  sm: { box: "size-6", icon: 14, text: "text-label" },
  default: { box: "size-7", icon: 16, text: "text-label" },
  lg: { box: "size-8", icon: 18, text: "text-body-sm" },
  xl: { box: "size-10", icon: 22, text: "text-body" },
};

/** A station's look: its role color (fill, ring, ink) and its gear as a Lucide icon. */
interface Look {
  color: string;
  icon: LucideIcon;
}

// The five role colors of the brand (`--fogon-color-role-*`, both themes); the gear follows `design/brand/brigade`.
const LOOKS: Readonly<Record<string, Look>> = {
  "chief-of-staff": {
    color: "bg-role-chief-of-staff/15 text-role-chief-of-staff ring-role-chief-of-staff/30",
    icon: Headset,
  },
  architect: {
    color: "bg-role-architect/15 text-role-architect ring-role-architect/30",
    icon: PencilRuler,
  },
  developer: {
    color: "bg-role-developer/15 text-role-developer ring-role-developer/30",
    icon: Laptop,
  },
  devops: { color: "bg-role-devops/15 text-role-devops ring-role-devops/30", icon: Wrench },
  ciso: { color: "bg-role-ciso/15 text-role-ciso ring-role-ciso/30", icon: ShieldCheck },
};

const NEUTRAL = "bg-surface-raised text-ink-muted ring-surface-border";

/** Stations outside the five keep the neutral color but still get a meaningful icon. */
const EXTRA_ICONS: Readonly<Record<string, LucideIcon>> = {
  qa: FlaskConical,
  "ci-gate": GitPullRequest,
};

/** Words an initial never stands for: `chief-of-staff` is "CS". */
const SMALL_WORDS = new Set(["of", "the", "and"]);

/** "RM" for `release-manager`, "CS" for `chief-of-staff`, "D" for `developer`. */
function initials(station: string): string {
  const parts = station
    .split(/[-_\s]+/)
    .filter((part) => part !== "" && !SMALL_WORDS.has(part.toLowerCase()));
  const letters = parts.length > 1 ? `${parts[0]?.[0]}${parts[1]?.[0]}` : (parts[0]?.[0] ?? "?");
  return letters.toUpperCase();
}

/** Props of {@link StationAvatar}. */
export interface StationAvatarProps extends Omit<HTMLAttributes<HTMLSpanElement>, "children"> {
  /** The station's slug (`developer`, `chief-of-staff`, or a custom one). */
  station: string;
  size?: AvatarSize;
  /** The role's gear as an icon (default), or the station's initials. */
  variant?: "icon" | "initials";
  /** A state dot on its corner. */
  status?: StatusKey;
  /** The accessible name, when the avatar stands alone; without it, it is decorative next to the name. */
  label?: string;
}

/**
 * A station's avatar in its role color, fixed size (never shrinks). Rows (the burners, the line), tables and chat
 * authors use this; the brand's Ember stays for the brand moments (the header, empty states, Welcome, the footer).
 */
export function StationAvatar({
  station,
  size = "default",
  variant = "icon",
  status,
  label,
  className,
  ...props
}: StationAvatarProps) {
  const look = LOOKS[station];
  const Icon = look?.icon ?? EXTRA_ICONS[station] ?? ChefHat;
  const box = BOX[size];
  return (
    <span
      data-station={station}
      {...(label === undefined ? { "aria-hidden": true } : { role: "img", "aria-label": label })}
      className={cn(
        "relative inline-grid shrink-0 place-items-center rounded-full font-semibold ring-1 ring-inset",
        box.box,
        box.text,
        look?.color ?? NEUTRAL,
        className,
      )}
      {...props}
    >
      {variant === "icon" ? (
        <Icon aria-hidden size={box.icon} strokeWidth={1.75} />
      ) : (
        initials(station)
      )}
      {status !== undefined && (
        // The cut-out keeps the dot apart from the avatar's ring.
        <span className="absolute -right-1 -bottom-1 grid place-items-center rounded-full bg-surface-background p-0.5">
          <StatusDot status={status} decorative />
        </span>
      )}
    </span>
  );
}

/** Props of {@link Monogram}. */
export interface MonogramProps extends Omit<HTMLAttributes<HTMLSpanElement>, "children"> {
  /** The project's name; its first letter is drawn. */
  name: string;
  size?: Exclude<AvatarSize, "xl">;
  /** The current project: filled with the primary color. */
  active?: boolean;
  /** The accessible name, when it stands alone; decorative next to the name by default. */
  label?: string;
}

/** A project's initial in a rounded square (the sidebar's projects, the chat header). */
export function Monogram({
  name,
  size = "xs",
  active = false,
  label,
  className,
  ...props
}: MonogramProps) {
  const box = BOX[size];
  return (
    <span
      {...(label === undefined ? { "aria-hidden": true } : { role: "img", "aria-label": label })}
      className={cn(
        // A rounded square: projects are squares, stations (StationAvatar) are circles.
        "inline-grid shrink-0 place-items-center rounded-[30%] font-semibold transition-colors",
        box.box,
        box.text,
        active
          ? "bg-primary text-primary-foreground"
          : "bg-surface-raised text-ink-muted ring-1 ring-surface-border ring-inset",
        className,
      )}
      {...props}
    >
      {name.trim().charAt(0).toUpperCase() || "?"}
    </span>
  );
}
