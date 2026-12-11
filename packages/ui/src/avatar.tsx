import { type PerspectiveKey, perspectiveOf } from "@fogon/ui-tokens/perspectives";
import type { StatusKey } from "@fogon/ui-tokens/status";
import {
  type ComponentType,
  createContext,
  type HTMLAttributes,
  type ReactNode,
  useContext,
} from "react";
import { cn } from "./lib/cn.ts";
import { StatusDot } from "./status.tsx";

/**
 * The avatar sizes: 20, 24, 28, 32, 40, 56 and 104 px. Nothing smaller: an avatar below 20 px stops reading. `lg`
 * (32 px) leads a two-line row, `sm` fits a table's row, `xs` sits inside a line of text, `2xl` a card header and
 * `hero` (104 px) a profile header. The character inside drops detail as it shrinks (`characterDetail`).
 */
export type AvatarSize = "xs" | "sm" | "default" | "lg" | "xl" | "2xl" | "hero";

/** Every size, smallest first (the gallery shows each). */
export const AVATAR_SIZES: readonly AvatarSize[] = [
  "xs",
  "sm",
  "default",
  "lg",
  "xl",
  "2xl",
  "hero",
];

/** Each size: the box, its px, the tile's radius (`size x 0.28`, as Andrew's profile tile) and the initials' text. */
const BOX: Record<AvatarSize, { box: string; px: number; radius: string; text: string }> = {
  xs: { box: "size-5", px: 20, radius: "rounded-[6px]", text: "text-label" },
  sm: { box: "size-6", px: 24, radius: "rounded-[7px]", text: "text-label" },
  default: { box: "size-7", px: 28, radius: "rounded-[8px]", text: "text-label" },
  lg: { box: "size-8", px: 32, radius: "rounded-[9px]", text: "text-body-sm" },
  xl: { box: "size-10", px: 40, radius: "rounded-[11px]", text: "text-body" },
  "2xl": { box: "size-14", px: 56, radius: "rounded-[16px]", text: "text-body-lg" },
  hero: { box: "size-26", px: 104, radius: "rounded-[29px]", text: "text-title" },
};

/**
 * The tile of each perspective: its colour at 10 % for the fill and 28 % for the edge, and the ink of the initials
 * (`--fogon-color-perspective-*`, both themes). Static class names, so Tailwind finds them.
 */
const TILES: Readonly<Record<PerspectiveKey, string>> = {
  agent: "bg-perspective-agent/10 text-perspective-agent ring-perspective-agent/28",
  security: "bg-perspective-security/10 text-perspective-security ring-perspective-security/28",
  architecture:
    "bg-perspective-architecture/10 text-perspective-architecture ring-perspective-architecture/28",
  infra: "bg-perspective-infra/10 text-perspective-infra ring-perspective-infra/28",
  frontend: "bg-perspective-frontend/10 text-perspective-frontend ring-perspective-frontend/28",
  backend: "bg-perspective-backend/10 text-perspective-backend ring-perspective-backend/28",
  qa: "bg-perspective-qa/10 text-perspective-qa ring-perspective-qa/28",
  unknown: "bg-surface-raised text-ink-muted ring-surface-border",
};

/** How much a perspective's character moves: `calm` in rows, `lively` in a header, `still` not at all. */
export type PerspectiveCharacterMotion = "lively" | "calm" | "still";

/** What {@link PerspectiveAvatar} asks of the character it draws (`PerspectiveCharacter` of `@fogon/brand` fits). */
export interface PerspectiveCharacterProps {
  perspective: string;
  agent?: string;
  state?: StatusKey;
  /** The width and height in px. */
  size: number;
  motion?: PerspectiveCharacterMotion;
  /** Always: the avatar carries the accessible name. */
  decorative: true;
}

/**
 * The character slot. `@fogon/ui` sits below `@fogon/brand` in the package graph, so it cannot import the
 * characters; the app fills the slot once with `PerspectiveCharacter` (`app/App.tsx`). Without it the avatar shows the
 * perspective's initials in its tile.
 */
const CharacterSlot = createContext<ComponentType<PerspectiveCharacterProps> | null>(null);

/** Gives every {@link PerspectiveAvatar} below it the brand's characters. */
export function PerspectiveCharacterProvider({
  character,
  children,
}: {
  character: ComponentType<PerspectiveCharacterProps>;
  children: ReactNode;
}) {
  return <CharacterSlot.Provider value={character}>{children}</CharacterSlot.Provider>;
}

/** Words an initial never stands for: `chief-of-staff` would be "CS". */
const SMALL_WORDS = new Set(["of", "the", "and"]);

/** "RM" for `release-manager`, "F" for `frontend`. */
function initials(perspective: string): string {
  const parts = perspective
    .split(/[-_\s]+/)
    .filter((part) => part !== "" && !SMALL_WORDS.has(part.toLowerCase()));
  const letters = parts.length > 1 ? `${parts[0]?.[0]}${parts[1]?.[0]}` : (parts[0]?.[0] ?? "?");
  return letters.toUpperCase();
}

/** Props of {@link PerspectiveAvatar}. */
export interface PerspectiveAvatarProps extends Omit<HTMLAttributes<HTMLSpanElement>, "children"> {
  /** The perspective (`agent`, `security`, `frontend`…), or a custom slug that gets the neutral tile. */
  perspective: string;
  /** The agent's name; only offsets the character's animation phase. */
  agent?: string;
  /** The state; the character shows it. Without one it rests, awake. */
  state?: StatusKey;
  size?: AvatarSize;
  /**
   * `character` in its perspective's tile (the default), `bare` without the tile (burners, heroes), or the perspective's
   * `initials`. `icon` is the old name of `character`.
   */
  variant?: "character" | "bare" | "initials" | "icon";
  /** The character's motion budget; by default calm up to 40 px (rows) and lively from 56 px. */
  motion?: PerspectiveCharacterMotion;
  /** A state dot on its corner. */
  status?: StatusKey;
  /** The accessible name, when the avatar stands alone; without it, it is decorative next to the name. */
  label?: string;
}

/**
 * A perspective's avatar: its character (`@fogon/brand`, through {@link PerspectiveCharacterProvider}), in a tile of its
 * colour, fixed size (never shrinks).
 * Rows (the burners, the line), tables, the pass's checks and chat authors use it; the brand's Ember stays for brand
 * moments (empty states, Welcome, the sidebar footer).
 */
export function PerspectiveAvatar({
  perspective,
  agent,
  state,
  size = "default",
  variant = "character",
  motion,
  status,
  label,
  className,
  ...props
}: PerspectiveAvatarProps) {
  const Character = useContext(CharacterSlot);
  const key = perspectiveOf(perspective);
  const box = BOX[size];
  const bare = variant === "bare";
  if (perspective === "" || perspective === "unmapped") {
    // A run nothing took: an empty slot (a dashed tile with a dot), so no character suggests a
    // perspective that is not there. Its name beside it says "No station".
    return (
      <span
        data-perspective={perspective}
        data-unattributed
        {...(label === undefined ? { "aria-hidden": true } : { role: "img", "aria-label": label })}
        className={cn(
          "relative inline-grid shrink-0 place-items-center border border-dashed border-line-control",
          box.box,
          box.radius,
          className,
        )}
        {...props}
      >
        <span className="size-1.5 rounded-full bg-ink-faint" />
      </span>
    );
  }
  return (
    <span
      data-perspective={perspective}
      {...(label === undefined ? { "aria-hidden": true } : { role: "img", "aria-label": label })}
      className={cn(
        "relative inline-grid shrink-0 place-items-center font-semibold",
        box.box,
        box.radius,
        bare ? null : ["ring-1 ring-inset", box.text, TILES[key]],
        className,
      )}
      {...props}
    >
      {variant === "initials" || Character === null ? (
        initials(perspective)
      ) : (
        <Character
          perspective={perspective}
          agent={agent}
          state={state}
          size={box.px}
          motion={motion}
          decorative
        />
      )}
      {status !== undefined && (
        // The cut-out keeps the dot apart from the avatar's edge.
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
  size?: Exclude<AvatarSize, "xl" | "2xl" | "hero">;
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
        // A rounded square: projects are squares, perspectives (PerspectiveAvatar) are circles.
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
