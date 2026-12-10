import type { ReactNode } from "react";

/** What a `renderLink` prop receives: draw a link to `href` with this class and children. */
export interface LinkRenderProps {
  href: string;
  className: string;
  children: ReactNode;
}

/** Draws a link with the app's router (`<Link to={href}>`); components use a plain `<a>` without one. */
export type RenderLink = (link: LinkRenderProps) => ReactNode;

/** The plain `<a>` the components use when no router link is given. */
export function plainLink({ href, className, children }: LinkRenderProps) {
  return (
    <a href={href} className={className}>
      {children}
    </a>
  );
}
