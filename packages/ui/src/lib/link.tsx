import type { ReactNode } from "react";

/** What a `renderLink` prop receives: draw a link to `href` with this class and children, and spread the rest. */
export interface LinkRenderProps {
  href: string;
  className: string;
  children: ReactNode;
  /** Set on the selected row of a list: pass it to the link. */
  "aria-current"?: "true";
  /** A row's `data-*` markers (a screen finds its row again with them): pass them to the link. */
  [data: `data-${string}`]: string | undefined;
}

/** Draws a link with the app's router (`<Link to={href}>`); components use a plain `<a>` without one. */
export type RenderLink = (link: LinkRenderProps) => ReactNode;

/** The plain `<a>` the components use when no router link is given. */
export function plainLink({ href, className, children, ...rest }: LinkRenderProps) {
  return (
    <a href={href} className={className} {...rest}>
      {children}
    </a>
  );
}
