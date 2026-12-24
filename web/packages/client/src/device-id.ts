/** This browser's id, kept in `localStorage` (one session per device). */
const DEVICE_KEY = "allez:device-id";

export function deviceId(): string {
  const make = () => `web-${crypto.randomUUID()}`;
  try {
    const store = globalThis.localStorage;
    if (!store) return make();
    const kept = store.getItem(DEVICE_KEY);
    if (kept) return kept;
    const id = make();
    store.setItem(DEVICE_KEY, id);
    return id;
  } catch {
    return make();
  }
}
