import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { ServerClock } from "../src/clock.js";
import { Keepalive } from "../src/keepalive.js";
import type { SignalClient } from "../src/signal.js";

const DAY = 24 * 60 * 60_000;
const jwt = (expMs: number) => `h.${btoa(JSON.stringify({ exp: expMs / 1000 }))}.s`;

describe("renewing a token that lasts long", () => {
  beforeEach(() => void vi.useFakeTimers({ now: 1_800_000_000_000 }));
  afterEach(() => void vi.useRealTimers());

  it("waits its whole life, beyond what one timer can hold", async () => {
    const asked: string[] = [];
    const signal = { closed: false, request: async (t: string) => (asked.push(t), {}) } as unknown as SignalClient;
    const expires = Date.now() + 60 * DAY;
    const token = async () => jwt(Date.now() + 60 * DAY);
    const keepalive = new Keepalive(new ServerClock(), { token, pingIntervalMs: DAY }, token);
    keepalive.start(signal, jwt(expires));
    const renewals = () => asked.filter((t) => t === "auth.renew").length;

    // Each step is shorter than the longest timer.
    for (let day = 1; day < 60; day++) await vi.advanceTimersByTimeAsync(DAY);
    expect(renewals()).toBe(0);
    await vi.advanceTimersByTimeAsync(DAY - 61_000);
    expect(renewals()).toBe(0);
    await vi.advanceTimersByTimeAsync(2_000);
    expect(renewals()).toBe(1);

    keepalive.stop();
    await vi.advanceTimersByTimeAsync(DAY);
    expect(renewals()).toBe(1);
  });
});
