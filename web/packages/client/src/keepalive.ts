import type { ServerClock } from "./clock.js";
import { tokenExpiry } from "./reconnect.js";
import type { RoomOptions } from "./room-types.js";
import type { SignalClient } from "./signal.js";

/** The longest wait a browser timer can hold (about 24.8 days); beyond it, it fires at once. */
const LONGEST_TIMER_MS = 2 ** 31 - 1;

/** Pings (connection liveness and the server clock) and token renewal, for one connection at a time. */
export class Keepalive {
  private signal: SignalClient | undefined;
  private pingTimer: ReturnType<typeof setInterval> | undefined;
  private renewTimer: ReturnType<typeof setTimeout> | undefined;

  constructor(
    private readonly clock: ServerClock,
    private readonly options: Pick<RoomOptions, "pingIntervalMs" | "pingTimeoutMs" | "token">,
    private readonly token: () => Promise<string>,
  ) {}

  /** A new connection joined with `token`. */
  start(signal: SignalClient, token: string): void {
    this.stop();
    this.signal = signal;
    this.startPings(signal);
    this.scheduleRenewal(token);
  }

  stop(): void {
    clearInterval(this.pingTimer);
    clearTimeout(this.renewTimer);
  }

  /** A ping without a pong in time closes the signal: the room then reconnects. */
  private startPings(signal: SignalClient): void {
    const timeout = this.options.pingTimeoutMs ?? 5_000;
    const ping = async () => {
      if (signal.closed) return;
      const t0 = Date.now();
      const lost = setTimeout(() => signal.close(4000, "keepalive timeout"), timeout);
      try {
        const pong = await signal.request("ping", { t0 });
        this.clock.add(t0, pong.t1, pong.t2, Date.now());
      } catch {
        // The close handles it.
      } finally {
        clearTimeout(lost);
      }
    };
    void ping();
    this.pingTimer = setInterval(ping, this.options.pingIntervalMs ?? 5_000);
  }

  /** Renew 60 s before the token expires (needs a token function). */
  private scheduleRenewal(token: string): void {
    clearTimeout(this.renewTimer);
    const exp = tokenExpiry(token);
    if (exp === undefined || typeof this.options.token === "string") return;
    const wait = Math.max(0, exp - Date.now() - 60_000);
    if (wait > LONGEST_TIMER_MS) this.renewTimer = setTimeout(() => this.scheduleRenewal(token), LONGEST_TIMER_MS);
    else this.renewTimer = setTimeout(() => void this.renew(), wait);
  }

  /** Renew now (also when the server warns the token is expiring). */
  async renew(): Promise<void> {
    const signal = this.signal;
    if (!signal || signal.closed || typeof this.options.token === "string") return;
    try {
      const token = await this.token();
      await signal.request("auth.renew", { token });
      this.scheduleRenewal(token);
    } catch {
      clearTimeout(this.renewTimer);
      this.renewTimer = setTimeout(() => void this.renew(), 5_000);
    }
  }
}
