import { type RoleKey, stationRole } from "@fogon/ui-tokens/roles";
import type { HTMLAttributes, ReactNode, Ref } from "react";
import { cn } from "./lib/cn.ts";

/** The ink of each role's name line (`--fogon-color-role-*`, both themes); static, so Tailwind finds them. */
const ROLE_INK: Readonly<Record<RoleKey, string>> = {
  "chief-of-staff": "text-role-chief-of-staff",
  developer: "text-role-developer",
  qa: "text-role-qa",
  "ci-gate": "text-role-ci-gate",
  architect: "text-role-architect",
  devops: "text-role-devops",
  ciso: "text-role-ciso",
  unknown: "text-ink-muted",
};

/** Props of {@link ProfileHeader}. */
export interface ProfileHeaderProps extends Omit<HTMLAttributes<HTMLElement>, "title"> {
  /** Whose profile: the name, at the profile size (26 px). */
  title: ReactNode;
  /**
   * `h1` (default) when the profile is the page; `h2` when it sits beside a list that holds the page's title
   * (`MasterDetail`).
   */
  titleAs?: "h1" | "h2";
  /** The portrait before the name: a `StationAvatar size="hero"` (104 px). */
  media?: ReactNode;
  /** The role slug, whose colour `subtitle` wears; an unknown role reads in muted ink. */
  station?: string;
  /** One line under the name: the role, in its colour. Leave it out when the name already says it. */
  subtitle?: ReactNode;
  /** The live state beside the name: a `StatusBadge` from fogond's data. */
  status?: ReactNode;
  /** The lede: what this one does, two lines at most. */
  description?: ReactNode;
  /** Read-only facts on the right (provider, runtime), wrapping under the name on a narrow window. */
  meta?: ReactNode;
  /** The way back on a narrow window, a `Breadcrumb` above everything. */
  breadcrumb?: ReactNode;
  /** A header-tabs row (`<TabsList variant="header">`) on the bottom edge. */
  tabs?: ReactNode;
  ref?: Ref<HTMLElement>;
}

/**
 * The header of one thing's profile (a station of the brigade), as a `Page`'s `header`: the 104 px portrait, the
 * name at 26 px with its live state, the role in its colour, the lede, read-only facts on the right and the tabs on
 * the bottom edge, over a hairline. It stays at the top while the profile's body scrolls.
 */
export function ProfileHeader({
  title,
  titleAs: Heading = "h1",
  media,
  station,
  subtitle,
  status,
  description,
  meta,
  breadcrumb,
  tabs,
  className,
  ref,
  ...props
}: ProfileHeaderProps) {
  return (
    <header
      ref={ref as Ref<HTMLElement>}
      data-profile-header
      className={cn(
        "flex shrink-0 flex-col gap-4 border-b border-line-divider bg-surface-background px-[var(--fogon-page-inset,var(--fogon-page-gutter))] pt-5",
        tabs === undefined ? "pb-5" : "pb-0",
        className,
      )}
      {...props}
    >
      {breadcrumb}
      <div className="flex flex-wrap items-center gap-x-10 gap-y-4">
        <div className="flex min-w-[min(100%,20rem)] flex-1 items-center gap-5">
          {media !== undefined && <div className="flex shrink-0">{media}</div>}
          <div className="flex min-w-0 flex-1 flex-col gap-1">
            <div className="flex min-w-0 flex-wrap items-center gap-x-3 gap-y-1">
              <Heading className="min-w-0 truncate text-heading leading-8 font-bold tracking-title text-ink-foreground">
                {title}
              </Heading>
              {status}
            </div>
            {subtitle !== undefined && (
              <p
                className={cn(
                  "text-body font-semibold",
                  ROLE_INK[station === undefined ? "unknown" : stationRole(station)],
                )}
              >
                {subtitle}
              </p>
            )}
            {description !== undefined && (
              <p className="line-clamp-2 max-w-[72ch] text-body text-ink-muted">{description}</p>
            )}
          </div>
        </div>
        {meta !== undefined && (
          <div className="flex shrink-0 flex-wrap items-start gap-x-6 gap-y-3">{meta}</div>
        )}
      </div>
      {tabs !== undefined && <div className="-mb-px">{tabs}</div>}
    </header>
  );
}
