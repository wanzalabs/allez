import type { Emitter } from "@allezrtc/client";
import { useCallback, useRef, useSyncExternalStore } from "react";

type AnyEmitter = Pick<Emitter<Record<string, unknown>>, "on">;

/**
 * A value read from an emitter, re-read when any of `events` fires (and
 * when the emitter or `deps` change). `read` must return a new object
 * when the value changed: the hook caches it between events, as
 * `useSyncExternalStore` needs.
 */
export function useEmitterValue<E extends AnyEmitter | undefined, T>(emitter: E, events: readonly string[], read: (emitter: E) => T, deps: readonly unknown[] = []): T {
  const cache = useRef<{ emitter: E; deps: readonly unknown[]; value: T; dirty: boolean } | undefined>(undefined);
  const key = events.join(",");
  const subscribe = useCallback(
    (changed: () => void) => {
      if (!emitter) return () => undefined;
      const offs = key.split(",").map((e) =>
        emitter.on(e, () => {
          if (cache.current) cache.current.dirty = true;
          changed();
        }),
      );
      return () => offs.forEach((off) => off());
    },
    [emitter, key],
  );
  const get = () => {
    const c = cache.current;
    if (!c || c.dirty || c.emitter !== emitter || c.deps.length !== deps.length || c.deps.some((d, i) => !Object.is(d, deps[i]))) {
      const next = { emitter, deps, value: read(emitter), dirty: false };
      cache.current = next;
      return next.value;
    }
    return c.value;
  };
  return useSyncExternalStore(subscribe, get, get);
}
