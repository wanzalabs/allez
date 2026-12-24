import type { DataSample } from "./data.js";

/** How long samples are kept to match against video frames. */
export const HISTORY_MS = 10_000;
const MAX_PER_PUBLISHER = 300;

/** Recent samples per publisher, to find what was current at a given moment. */
export class DataHistory {
  private readonly byPublisher = new Map<string, DataSample[]>();

  add(s: DataSample): void {
    let list = this.byPublisher.get(s.from);
    if (!list) {
      list = [];
      this.byPublisher.set(s.from, list);
    }
    list.push(s);
    const oldest = s.ts - HISTORY_MS;
    while (list.length && (list[0]!.ts < oldest || list.length > MAX_PER_PUBLISHER)) list.shift();
  }

  remove(userId: string): void {
    this.byPublisher.delete(userId);
  }

  /** Each publisher's newest sample taken at or before `ms` (server clock). */
  at(ms: number): Map<string, DataSample> {
    const out = new Map<string, DataSample>();
    for (const [user, samples] of this.byPublisher) {
      let best: DataSample | undefined;
      for (const s of samples) if (s.ts <= ms && (!best || s.ts >= best.ts)) best = s;
      if (best) out.set(user, best);
    }
    return out;
  }
}
