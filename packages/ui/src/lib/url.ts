/** The address when `target` is a plain `https:` URL with a host and no credentials; otherwise null. */
export function safeHttpsUrl(target: string): URL | null {
  try {
    const url = new URL(target);
    if (
      url.protocol !== "https:" ||
      url.hostname === "" ||
      url.username !== "" ||
      url.password !== ""
    ) {
      return null;
    }
    return url;
  } catch {
    return null;
  }
}
