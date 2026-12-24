import { describe, expect, it } from "vitest";

import { gradeHealth, summarizeSendStats } from "../src/index.js";

// A Chrome-shaped report for a 3-layer simulcast camera: r2 paused by the server's layer cap.
const report = (bytes: number[], packets: number[], lost: number, extra: Partial<Record<string, unknown>> = {}) =>
  new Map(
    Object.entries({
      o0: { type: "outbound-rtp", id: "o0", kind: "video", rid: "r0", bytesSent: bytes[0], packetsSent: packets[0], frameWidth: 180, frameHeight: 320, framesPerSecond: 15, qualityLimitationReason: "none" },
      o1: { type: "outbound-rtp", id: "o1", kind: "video", rid: "r1", bytesSent: bytes[1], packetsSent: packets[1], frameWidth: 360, frameHeight: 640, framesPerSecond: 30, qualityLimitationReason: "none", ...extra },
      o2: { type: "outbound-rtp", id: "o2", kind: "video", rid: "r2", bytesSent: bytes[2], packetsSent: packets[2], qualityLimitationReason: "none" },
      r0: { type: "remote-inbound-rtp", id: "r0", kind: "video", packetsLost: lost, roundTripTime: 0.08 },
      c: { type: "codec", id: "c", mimeType: "video/VP8" },
    }),
  ) as unknown as RTCStatsReport;

describe("send stats", () => {
  it("adds simulcast layers up, picks the best layer sent, and measures loss between calls", () => {
    const first = summarizeSendStats(report([1000, 4000, 0], [10, 40, 0], 0), undefined, 1_000);
    expect(first.stats.bitrateKbps).toBe(0);
    // Two seconds later: 100 kB more over both layers = 400 kbps; 100 packets sent, 5 lost.
    const next = summarizeSendStats(report([26000, 79000, 0], [35, 115, 0], 5), first.counters, 3_000);
    expect(next.stats).toMatchObject({ bitrateKbps: 400, fps: 30, width: 360, height: 640, layers: 2, limitedBy: "none", rttMs: 80 });
    expect(next.stats.packetLossPct).toBeCloseTo(4.8, 1);
  });

  it("reports why the browser lowers quality", () => {
    const s = summarizeSendStats(report([0, 0, 0], [0, 0, 0], 0, { qualityLimitationReason: "bandwidth" }), undefined).stats;
    expect(s.limitedBy).toBe("bandwidth");
  });
});

describe("health grade", () => {
  const ok = { at: 0, bitrateKbps: 1800, fps: 30, packetLossPct: 0, rttMs: 40, limitedBy: "none" as const };
  it("grades like streaming tools: excellent, good with a reason, poor with the worst first", () => {
    expect(gradeHealth(ok, { at: 0, bitrateKbps: 32, packetLossPct: 0 })).toEqual({ grade: "excellent", issues: [] });
    expect(gradeHealth({ ...ok, limitedBy: "cpu" })).toEqual({ grade: "good", issues: ["Your computer is struggling to encode video"] });
    expect(gradeHealth({ ...ok, rttMs: 250, packetLossPct: 6 })).toEqual({ grade: "poor", issues: ["High packet loss (6%)", "Raised latency (250 ms)"] });
    expect(gradeHealth({ ...ok, limitedBy: "bandwidth", bitrateKbps: 180, fps: 8 }).issues).toEqual(["Your network is limiting video quality", "Low frame rate (8 fps)"]);
  });
});
