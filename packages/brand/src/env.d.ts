declare module "*?raw" {
  const content: string;
  export default content;
}

// Vite's `import.meta.glob`, which the tests use to read the stylesheet as text (the package has no Vite types).
interface ImportMeta {
  glob<T>(
    pattern: string,
    options: { query: string; import: string; eager: true },
  ): Record<string, T>;
}
