/** Close codes after which the SDK must not reconnect. */
export const FINAL_CLOSE_CODES: ReadonlyMap<number, "expired" | "kicked" | "replaced" | "ended" | "refused"> = new Map([
  [4001, "expired"],
  [4003, "kicked"],
  [4009, "replaced"],
  [4010, "ended"],
  [4400, "refused"],
]);

/** How reconnecting is paced. */
export interface ReconnectOptions {
  /** How long to keep trying (the server's resume grace; default 30 s). */
  graceMs?: number;
  /** The first wait (default 250 ms); each next one doubles. */
  firstWaitMs?: number;
  /** The longest wait (default 8 s). */
  maxWaitMs?: number;
}

/** The wait before attempt `n` (from 0): doubling, capped, with 50–100 % jitter. */
export function backoff(n: number, options: ReconnectOptions = {}, random: () => number = Math.random): number {
  const first = options.firstWaitMs ?? 250;
  const base = Math.min(options.maxWaitMs ?? 8_000, first * 2 ** n);
  return Math.round(base * (0.5 + random() / 2));
}

/** A JWT's expiry (`exp`, Unix seconds) in ms, if it has one. */
export function tokenExpiry(token: string): number | undefined {
  const part = token.split(".")[1];
  if (!part) return undefined;
  try {
    const json = atob(part.replace(/-/g, "+").replace(/_/g, "/").padEnd(Math.ceil(part.length / 4) * 4, "="));
    const exp = (JSON.parse(json) as { exp?: unknown }).exp;
    return typeof exp === "number" ? exp * 1000 : undefined;
  } catch {
    return undefined;
  }
}

/** Resolves after `ms`, or as soon as `wake` is called. */
export function sleep(ms: number): { done: Promise<void>; wake: () => void } {
  let wake!: () => void;
  const done = new Promise<void>((resolve) => {
    const timer = setTimeout(resolve, ms);
    wake = () => {
      clearTimeout(timer);
      resolve();
    };
  });
  return { done, wake };
}
