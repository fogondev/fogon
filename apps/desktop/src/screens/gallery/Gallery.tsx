import {
  applyTheme,
  initTheme,
  isTheme,
  readStoredTheme,
  resolveTheme,
} from "@fogon/ui-tokens/theme";
import { useEffect } from "react";
import { useParams, useSearchParams } from "react-router";
import { NotFound } from "../../app/NotFound.tsx";
import { BrandPage } from "./BrandPage.tsx";
import { ComponentsPage } from "./ComponentsPage.tsx";
import { TokensPage } from "./TokensPage.tsx";

/** The gallery sections. */
const SECTIONS = ["tokens", "components", "brand"] as const;

/** The theme that is in effect: `?theme=`, else the human's pick, else the system. */
function effectiveTheme(requested: string | null) {
  const pick = isTheme(requested) ? requested : readStoredTheme(window.localStorage);
  const prefersLight =
    typeof window.matchMedia === "function" &&
    window.matchMedia("(prefers-color-scheme: light)").matches;
  return resolveTheme(pick, prefersLight);
}

/**
 * `/dev/gallery[/:section]`. Needs no daemon. `?theme=dark|light` previews a theme without storing it and
 * `?fixture=<name>` selects a variant, so the E2E suite can open every state directly.
 */
export function Gallery() {
  const { section = "tokens" } = useParams();
  const [params] = useSearchParams();
  const requested = params.get("theme");
  const fixture = params.get("fixture");

  useEffect(() => {
    if (!isTheme(requested)) {
      return;
    }
    applyTheme(document.documentElement, requested);
    return () => initTheme(document.documentElement, window.localStorage);
  }, [requested]);

  if (!SECTIONS.includes(section as (typeof SECTIONS)[number])) {
    return <NotFound />;
  }
  return (
    <main className="p-8" data-testid="gallery" data-section={section} data-fixture={fixture ?? ""}>
      <h1>Gallery</h1>
      {section === "components" && <ComponentsPage fixture={fixture} />}
      {section === "brand" && <BrandPage fixture={fixture} />}
      {section === "tokens" && <TokensPage theme={effectiveTheme(requested)} />}
    </main>
  );
}
