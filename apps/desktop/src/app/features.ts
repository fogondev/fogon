/**
 * `/dev/gallery` exists in debug and `e2e` builds, and in release builds only when the build sets
 * `VITE_FOGON_GALLERY=1`. The values are replaced at build time, so a plain release build drops the route.
 */
export const GALLERY_ENABLED: boolean =
  import.meta.env.DEV ||
  import.meta.env.MODE === "e2e" ||
  import.meta.env.VITE_FOGON_GALLERY === "1";
