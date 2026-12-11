import { Button, IconButton, Menu } from "@fogon/ui";
import { ZoomIn, ZoomOut } from "lucide-react";
import { isMacPlatform } from "./sidebar-layout.ts";
import { canZoom, DEFAULT_ZOOM, useZoom, zoomPercent, zoomShortcutKeys } from "./zoom.ts";

const ICON = { size: 16, strokeWidth: 1.75, "aria-hidden": true } as const;

/**
 * The zoom in the sidebar footer, under the kitchen's Ember card: a row like the nav's (its icon on the same 28 px
 * line, the level on its right), only the icon on the rail. It opens zoom in, zoom out and actual size, each with
 * its shortcut, so the keys can be found here. Its accessible name says the level ("Zoom: 110%").
 */
export function ZoomMenu({ rail = false }: { rail?: boolean }) {
  const { zoom, step } = useZoom();
  const mac = isMacPlatform();
  const label = `Zoom: ${zoomPercent(zoom)}`;
  return (
    <Menu
      label={label}
      align={rail ? "start" : "end"}
      trigger={
        rail ? (
          <IconButton label={label}>
            <ZoomIn {...ICON} />
          </IconButton>
        ) : (
          <Button
            variant="ghost"
            aria-label={label}
            className="w-full justify-start gap-3 px-2 font-normal"
          >
            <span className="grid size-5 shrink-0 place-items-center text-ink-faint">
              <ZoomIn {...ICON} />
            </span>
            Zoom
            <span className="ml-auto text-label text-ink-faint tabular-nums">
              {zoomPercent(zoom)}
            </span>
          </Button>
        )
      }
      items={[
        {
          label: "Zoom in",
          icon: <ZoomIn {...ICON} />,
          shortcut: zoomShortcutKeys("in", mac),
          disabled: !canZoom(zoom, "in"),
          onSelect: () => step("in"),
        },
        {
          label: "Zoom out",
          icon: <ZoomOut {...ICON} />,
          shortcut: zoomShortcutKeys("out", mac),
          disabled: !canZoom(zoom, "out"),
          onSelect: () => step("out"),
        },
        { type: "separator" },
        {
          label: `Actual size (${zoomPercent(DEFAULT_ZOOM)})`,
          shortcut: zoomShortcutKeys("reset", mac),
          disabled: zoom === DEFAULT_ZOOM,
          onSelect: () => step("reset"),
        },
      ]}
    />
  );
}
