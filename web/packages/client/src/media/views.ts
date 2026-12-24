import type { ViewSize } from "../protocol/generated/index.js";

/** How long view changes settle before they're reported. */
export const VIEW_DEBOUNCE_MS = 300;

/**
 * Where a remote video is shown: visible if any of its elements is on
 * screen; the largest one's size (device pixels) picks the quality.
 */
export class ViewTracker {
  private readonly shown = new Map<Element, { visible: boolean; size: ViewSize }>();
  private timer: ReturnType<typeof setTimeout> | undefined;
  private intersection: IntersectionObserver | undefined;
  private resize: ResizeObserver | undefined;
  private last: string | undefined;

  constructor(private readonly report: (visible: boolean, size?: ViewSize) => void) {}

  /** Watch `element`; returns a function that stops. */
  add(element: Element): () => void {
    if (typeof IntersectionObserver === "undefined" || typeof ResizeObserver === "undefined") return () => undefined;
    this.intersection ??= new IntersectionObserver((entries) => {
      for (const e of entries) this.entry(e.target).visible = e.isIntersecting;
      this.changed();
    });
    this.resize ??= new ResizeObserver((entries) => {
      const ratio = globalThis.devicePixelRatio || 1;
      for (const e of entries) this.entry(e.target).size = { w: Math.round(e.contentRect.width * ratio), h: Math.round(e.contentRect.height * ratio) };
      this.changed();
    });
    this.entry(element);
    this.intersection.observe(element);
    this.resize.observe(element);
    return () => {
      this.intersection?.unobserve(element);
      this.resize?.unobserve(element);
      this.shown.delete(element);
      this.changed();
    };
  }

  private entry(element: Element): { visible: boolean; size: ViewSize } {
    let e = this.shown.get(element);
    if (!e) {
      e = { visible: false, size: { w: 0, h: 0 } };
      this.shown.set(element, e);
    }
    return e;
  }

  private changed(): void {
    clearTimeout(this.timer);
    this.timer = setTimeout(() => {
      const on = [...this.shown.values()].filter((v) => v.visible && v.size.w > 0 && v.size.h > 0);
      const size = on.length ? { w: Math.max(...on.map((v) => v.size.w)), h: Math.max(...on.map((v) => v.size.h)) } : undefined;
      const said = JSON.stringify([on.length > 0, size]);
      if (said === this.last) return;
      this.last = said;
      this.report(on.length > 0, size);
    }, VIEW_DEBOUNCE_MS);
  }

  dispose(): void {
    clearTimeout(this.timer);
    this.intersection?.disconnect();
    this.resize?.disconnect();
    this.shown.clear();
  }
}
