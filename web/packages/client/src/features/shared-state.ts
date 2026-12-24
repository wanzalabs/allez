import { ServerError } from "../errors.js";
import type { AnyJson, Snapshot, StateEntry } from "../protocol/generated/index.js";
import type { ServerEvent } from "../signal.js";
import type { RoomPort } from "./port.js";

/**
 * Shared room state: keys everyone sees, with revisions for safe
 * concurrent updates.
 *
 * ```ts
 * await room.sharedState.update("agenda", (old) => ({ step: ((old as { step?: number })?.step ?? 0) + 1 }));
 * ```
 */
export class SharedState {
  private readonly map = new Map<string, StateEntry>();
  private readonly waiters = new Set<() => void>();

  constructor(
    private readonly port: RoomPort,
    private readonly changed: (key: string, entry: StateEntry | undefined) => void,
  ) {}

  /** Every key. */
  get values(): ReadonlyMap<string, StateEntry> {
    return this.map;
  }

  get(key: string): StateEntry | undefined {
    return this.map.get(key);
  }

  /**
   * Write `value` (any JSON but null). To change an existing key safely,
   * pass its current `ifRev`; a key that changed meanwhile fails with a
   * `conflict` `ServerError`. Resolves with the key's new revision.
   */
  async set(key: string, value: AnyJson, ifRev?: number): Promise<number> {
    return (await this.port.request("state.set", { key, value, ...(ifRev === undefined ? {} : { if_rev: ifRev }) })).rev;
  }

  /** Read, change, write; retried on conflicts. `change` gets the current value (undefined if none). */
  async update(key: string, change: (current: AnyJson | undefined) => AnyJson, maxAttempts = 5): Promise<number> {
    for (let attempt = 1; ; attempt++) {
      const current = this.map.get(key);
      try {
        return await this.set(key, change(current?.value), current?.rev ?? 0);
      } catch (e) {
        if (!(e instanceof ServerError) || e.code !== "conflict" || attempt >= maxAttempts) throw e;
        // The error carries no revision: wait for the newer value.
        await this.changedFrom(key, current?.rev, 2_000);
      }
    }
  }

  /** Delete `key` (only if still at `ifRev`, when given). */
  async delete(key: string, ifRev?: number): Promise<void> {
    await this.port.request("state.delete", { key, ...(ifRev === undefined ? {} : { if_rev: ifRev }) });
  }

  private changedFrom(key: string, rev: number | undefined, timeoutMs: number): Promise<void> {
    if (this.map.get(key)?.rev !== rev) return Promise.resolve();
    return new Promise((resolve) => {
      const check = () => {
        if (this.map.get(key)?.rev === rev) return;
        done();
      };
      const timer = setTimeout(() => done(), timeoutMs);
      const done = () => {
        clearTimeout(timer);
        this.waiters.delete(check);
        resolve();
      };
      this.waiters.add(check);
    });
  }

  /** @internal */
  reset(snapshot: Snapshot): void {
    const before = new Map(this.map);
    this.map.clear();
    for (const [k, v] of Object.entries(snapshot.state)) this.map.set(k, v);
    for (const [k, v] of this.map) if (before.get(k)?.rev !== v.rev) this.changed(k, v);
    for (const k of before.keys()) if (!this.map.has(k)) this.changed(k, undefined);
    for (const w of [...this.waiters]) w();
  }

  /** @internal */
  onEvent(event: ServerEvent): void {
    if (event.type !== "state.changed") return;
    const { key, value, rev, by } = event.payload;
    if (value === null) this.map.delete(key);
    else this.map.set(key, { value, rev, by });
    this.changed(key, this.map.get(key));
    for (const w of [...this.waiters]) w();
  }
}
