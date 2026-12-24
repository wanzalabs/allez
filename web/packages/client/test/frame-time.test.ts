import { describe, expect, it } from "vitest";

import { FrameTime } from "../src/media/frame-time.js";

const NTP = 2_208_988_800_000;
const report = (...stats: Record<string, unknown>[]) => stats;
const video = (jitterBufferDelay: number, jitterBufferEmittedCount: number, more = {}) => ({ type: "inbound-rtp", jitterBufferDelay, jitterBufferEmittedCount, ...more });

describe("the time of the frame on screen", () => {
  it("is unknown before the first frame", () => {
    expect(new FrameTime().read(report(), 5_000)).toBeUndefined();
    expect(new FrameTime().read(report(video(0, 0)), 5_000)).toBeUndefined();
  });

  it("is the browser's own when it says", () => {
    const now = 1_797_965_195_000;
    expect(new FrameTime().read(report(video(5, 10, { estimatedPlayoutTimestamp: now - 1036 + NTP })), now)).toBe(now - 1036);
  });

  it("allows for a report that the browser made a moment ago", () => {
    const now = 1_797_965_195_000;
    const local = 1_700_000_000_000;
    const read = (timestamp: number) => new FrameTime().read(report(video(5, 10, { timestamp, estimatedPlayoutTimestamp: now - 100 + NTP })), now, local);
    expect(read(local)).toBe(now - 100);
    expect(read(local - 40)).toBe(now - 60);
    // A device clock that was changed says nothing about the report's age.
    expect(read(local + 5_000)).toBe(now - 100);
    expect(read(local - 5_000)).toBe(now - 100);
  });

  it("else is worked out from how long recent frames were held, and half the round trip", () => {
    const t = new FrameTime();
    const pair = { type: "candidate-pair", nominated: true, currentRoundTripTime: 0.04 };
    // 100 frames held 50 ms, then 30 a second held 1 s.
    expect(t.read(report(video(5, 100), pair), 10_000)).toBe(10_000 - 50 - 20);
    expect(t.read(report(video(35, 130), pair), 11_000)).toBe(11_000 - 1000 - 20);
    expect(t.read(report(pair, video(65, 160)), 12_000)).toBe(12_000 - 1000 - 20);
    expect(t.read(report(video(68, 190)), 13_000)).toBe(13_000 - 100);
  });

  it("starts over when the counters do", () => {
    const t = new FrameTime();
    t.read(report(video(65, 160)), 10_000);
    expect(t.read(report(video(0.2, 10)), 10_500)).toBe(10_480);
  });
});
