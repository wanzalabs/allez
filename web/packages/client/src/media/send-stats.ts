/**
 * What a published track is sending, from the browser's WebRTC stats
 * (`outbound-rtp`, and the server's view in `remote-inbound-rtp`).
 */
export interface SendStats {
  /** When measured (ms since the epoch). */
  at: number;
  /** Sent since the last measurement, all simulcast layers together. */
  bitrateKbps: number;
  /** Video: frames per second of the best layer being sent. */
  fps?: number;
  /** Video: size of the best layer being sent. */
  width?: number;
  height?: number;
  /** Video: simulcast layers being sent now. */
  layers?: number;
  /** Video: why the browser is lowering quality (`none` when it isn't). */
  limitedBy?: "none" | "bandwidth" | "cpu" | "other";
  /** Packets lost on the way to the server, since the last measurement (0–100). */
  packetLossPct: number;
  /** Round trip to the server, when known. */
  rttMs?: number;
}

/** Counters carried from one measurement to the next. */
export interface SendCounters {
  at: number;
  bytes: number;
  packetsSent: number;
  packetsLost: number;
}

type Stat = Record<string, unknown> & { type: string; id: string };
const num = (v: unknown): number | undefined => (typeof v === "number" && Number.isFinite(v) ? v : undefined);

/** Summarise a sender's stats report; `prev` gives rates since the last one. */
export function summarize(report: Iterable<Stat> | RTCStatsReport, prev: SendCounters | undefined, now = Date.now()): { stats: SendStats; counters: SendCounters } {
  const all = [...(report as unknown as Map<string, Stat>).values()];
  const out = all.filter((s) => s.type === "outbound-rtp");
  const remote = all.filter((s) => s.type === "remote-inbound-rtp");
  const bytes = out.reduce((n, s) => n + (num(s.bytesSent) ?? 0), 0);
  const packetsSent = out.reduce((n, s) => n + (num(s.packetsSent) ?? 0), 0);
  const packetsLost = remote.reduce((n, s) => n + Math.max(0, num(s.packetsLost) ?? 0), 0);
  const counters = { at: now, bytes, packetsSent, packetsLost };
  const dt = prev ? now - prev.at : 0;
  const bitrateKbps = prev && dt > 0 ? Math.max(0, Math.round(((bytes - prev.bytes) * 8) / dt)) : 0;
  const sentNow = prev ? packetsSent - prev.packetsSent : 0;
  const lostNow = prev ? packetsLost - prev.packetsLost : 0;
  const packetLossPct = sentNow > 0 ? Math.round((Math.max(0, lostNow) / (sentNow + Math.max(0, lostNow))) * 1000) / 10 : 0;
  const rtts = remote.map((s) => num(s.roundTripTime)).filter((v): v is number => v !== undefined);
  const stats: SendStats = { at: now, bitrateKbps, packetLossPct, ...(rtts.length ? { rttMs: Math.round((rtts.reduce((a, b) => a + b, 0) / rtts.length) * 1000) } : {}) };

  const video = out.filter((s) => s.kind === "video" || s.mediaType === "video");
  if (video.length) {
    // A layer is being sent if it carries frames (active layers report a frame rate).
    const sending = video.filter((s) => (num(s.framesPerSecond) ?? 0) > 0 || (num(s.frameWidth) ?? 0) > 0);
    const best = [...sending].sort((a, b) => (num(b.frameWidth) ?? 0) * (num(b.frameHeight) ?? 0) - (num(a.frameWidth) ?? 0) * (num(a.frameHeight) ?? 0))[0];
    const reasons = video.map((s) => s.qualityLimitationReason).filter((r): r is string => typeof r === "string");
    const limitedBy = reasons.includes("bandwidth") ? "bandwidth" : reasons.includes("cpu") ? "cpu" : reasons.some((r) => r !== "none") ? "other" : "none";
    Object.assign(stats, {
      layers: sending.length,
      limitedBy,
      // Chrome leaves framesPerSecond out at times (a background tab): unknown, not 0.
      ...(best && num(best.framesPerSecond) !== undefined ? { fps: Math.round(num(best.framesPerSecond)!) } : {}),
      ...(best && num(best.frameWidth) ? { width: num(best.frameWidth), height: num(best.frameHeight) } : {}),
    });
  }
  return { stats, counters };
}
