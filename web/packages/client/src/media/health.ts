import type { SendStats } from "./send-stats.js";

/** Stream health, as streaming tools show it. */
export type HealthGrade = "excellent" | "good" | "poor";

export interface Health {
  grade: HealthGrade;
  /** Why it isn't excellent (for the host), most important first. */
  issues: string[];
}

/**
 * Grade what a host is sending (camera and microphone together): packet
 * loss, latency, frame rate, and whether the browser is lowering quality
 * because of the network or the computer. Thresholds follow common
 * streaming guidance (under 2% loss and 200 ms is fine; 5% or 400 ms hurts).
 */
export function gradeHealth(video: SendStats | undefined, audio?: SendStats): Health {
  const issues: { severe: boolean; text: string }[] = [];
  const loss = Math.max(video?.packetLossPct ?? 0, audio?.packetLossPct ?? 0);
  const rtt = Math.max(video?.rttMs ?? 0, audio?.rttMs ?? 0);
  if (loss >= 5) issues.push({ severe: true, text: `High packet loss (${loss}%)` });
  else if (loss >= 2) issues.push({ severe: false, text: `Some packet loss (${loss}%)` });
  if (rtt >= 400) issues.push({ severe: true, text: `High latency (${rtt} ms)` });
  else if (rtt >= 200) issues.push({ severe: false, text: `Raised latency (${rtt} ms)` });
  if (video) {
    if (video.limitedBy === "bandwidth") issues.push({ severe: video.bitrateKbps < 300, text: "Your network is limiting video quality" });
    if (video.limitedBy === "cpu") issues.push({ severe: false, text: "Your computer is struggling to encode video" });
    if (video.fps !== undefined && video.fps > 0 && video.fps < 10) issues.push({ severe: true, text: `Low frame rate (${video.fps} fps)` });
    else if (video.fps !== undefined && video.fps > 0 && video.fps < 20) issues.push({ severe: false, text: `Reduced frame rate (${video.fps} fps)` });
  }
  const grade: HealthGrade = issues.some((i) => i.severe) ? "poor" : issues.length ? "good" : "excellent";
  return { grade, issues: [...issues.filter((i) => i.severe), ...issues.filter((i) => !i.severe)].map((i) => i.text) };
}
