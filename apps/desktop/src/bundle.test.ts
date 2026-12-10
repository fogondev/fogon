import { build } from "vite";
import { describe, expect, it } from "vitest";

// Static checks over a real release build (no VITE_FOGON_GALLERY, no e2e mode), kept in memory.

interface Emitted {
  fileName: string;
  type: "chunk" | "asset";
  code?: string;
  source?: string | Uint8Array;
}

async function releaseBuild(): Promise<Emitted[]> {
  const result = await build({
    mode: "production",
    logLevel: "silent",
    build: { write: false, outDir: "dist-test" },
  });
  const outputs = Array.isArray(result) ? result : [result];
  return outputs.flatMap((output) => ("output" in output ? (output.output as Emitted[]) : []));
}

function text(file: Emitted): string {
  if (file.code !== undefined) {
    return file.code;
  }
  return typeof file.source === "string" ? file.source : new TextDecoder().decode(file.source);
}

describe("the release bundle", () => {
  it("has no /dev/gallery route, no e2e connection provider or folder picker, and serves fonts from the bundle", async () => {
    const files = await releaseBuild();
    const sources = files.filter((file) => /\.(js|css|html)$/.test(file.fileName));
    expect(sources.length).toBeGreaterThan(0);

    for (const file of sources) {
      const body = text(file);
      expect(body, `${file.fileName} has the gallery route`).not.toContain("/dev/gallery");
      expect(body, `${file.fileName} has the e2e provider`).not.toContain(
        "__FOGON_E2E_CONNECTION__",
      );
      expect(body, `${file.fileName} has the e2e folder picker`).not.toContain(
        "__FOGON_E2E_PICK_FOLDER__",
      );
    }

    const css = sources
      .filter((file) => file.fileName.endsWith(".css"))
      .map(text)
      .join("\n");
    const fontFaces = css.match(/@font-face\s*{[^}]*}/g) ?? [];
    expect(fontFaces.length).toBeGreaterThan(0);
    for (const face of fontFaces) {
      for (const url of face.matchAll(/url\(([^)]*)\)/g)) {
        const target = (url[1] ?? "").replaceAll(/["']/g, "");
        expect(target, face).toMatch(/^(\.\/|\.\.\/|\/)?assets\/|^\.\.?\//);
        expect(target).not.toMatch(/^(https?:|data:|\/\/)/);
      }
    }
  });
});
