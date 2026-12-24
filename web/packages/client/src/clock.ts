/**
 * The server's clock, estimated from keepalive pings:
 * offset = ((t1 − t0) + (t2 − t3)) / 2, the median of the last 8.
 */
export class ServerClock {
  /** How many offsets the median is taken over. */
  static readonly WINDOW = 8;

  private readonly samples: number[] = [];
  private offsetMs: number | undefined;

  /** Whether at least one ping has been answered. */
  get synced(): boolean {
    return this.offsetMs !== undefined;
  }

  /** Server time minus local time, in ms (0 until synced). */
  get offset(): number {
    return this.offsetMs ?? 0;
  }

  /** The server's time now in Unix ms (local time until synced). */
  nowMs(): number {
    return Date.now() + this.offset;
  }

  /** A ping sent at local `t0`, received at server `t1`, answered at server `t2`, back at local `t3`. */
  add(t0: number, t1: number, t2: number, t3: number): void {
    if (![t0, t1, t2, t3].every(Number.isFinite)) return;
    this.samples.push(Math.trunc((t1 - t0 + (t2 - t3)) / 2));
    if (this.samples.length > ServerClock.WINDOW) this.samples.shift();
    const sorted = [...this.samples].sort((a, b) => a - b);
    this.offsetMs = sorted[Math.floor(sorted.length / 2)];
  }
}
