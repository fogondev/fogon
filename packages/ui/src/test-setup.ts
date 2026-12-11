import { cleanup } from "@testing-library/react";
import { afterEach } from "vitest";

// jsdom has no ResizeObserver, which Radix's scroll area and tooltip use.
class ResizeObserverStub {
  observe() {}
  unobserve() {}
  disconnect() {}
}
globalThis.ResizeObserver ??= ResizeObserverStub;

// ...nor pointer capture, which Radix's toast swipe handling reads.
Element.prototype.hasPointerCapture ??= () => false;
Element.prototype.setPointerCapture ??= () => {};
Element.prototype.releasePointerCapture ??= () => {};

// ...nor scrollIntoView, which Radix's select calls on the picked option.
Element.prototype.scrollIntoView ??= () => {};

afterEach(cleanup);
