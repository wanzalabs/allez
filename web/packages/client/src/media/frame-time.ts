/** From the NTP epoch (1900) to Unix's (1970), in ms. */
const NTP_TO_UNIX_MS = 2_208_988_800_000;
/** The hold is averaged over at least this long. */
const WINDOW_MS = 1_000;
/** An older reading than this is a clock that jumped, not a reading kept for a moment. */
const MAX_AGE_MS = 1_000;

type Stats = { forEach(fn: (stat: Record<string, unknown>) => void): void };
type Held = { at: number; total: number; frames: number };

const num = (v: unknown): number | undefined => (typeof v === "number" && Number.isFinite(v) ? v : undefined);

/** How old a reading is, in ms. */
function age(at: number | undefined, localNow: number): number {
  const ms = at === undefined ? 0 : localNow - at;
  return ms > 0 && ms <= MAX_AGE_MS ? ms : 0;
}

/**
 * When the frame on screen was captured, from one received video's stats.
 *
 * - **Exact:** browsers report the frame's capture time when the publisher
 *   also sends sound (they work it out to keep lips in sync). The server
 *   writes the times it's based on with its own clock, so it
 *   compares directly with a data sample's `ts`. A browser may answer with
 *   a reading up to about 50 ms old, so its age is added: the video has
 *   moved on by that much.
 * - **Otherwise worked out:** now, less how long the browser holds frames
 *   before showing them and half the round trip. The publisher's own
 *   upload isn't known, so this runs late by about that much.
 */
export class FrameTime {
  private from: Held | undefined;
  private last: Held | undefined;

  /**
   * Server-clock ms, or undefined before the first frame. `now` is the
   * server's time now, and `localNow` this device's, which dates the report.
   */
  read(report: Stats, now: number, localNow = performance.timeOrigin + performance.now()): number | undefined {
    let exact: number | undefined;
    let held: Held | undefined;
    let rtt = 0;
    report.forEach((s) => {
      if (s.type === "inbound-rtp") {
        const ntp = num(s.estimatedPlayoutTimestamp);
        if (ntp !== undefined && ntp > NTP_TO_UNIX_MS) exact = Math.trunc(ntp - NTP_TO_UNIX_MS + age(num(s.timestamp), localNow));
        const total = num(s.jitterBufferDelay);
        const frames = num(s.jitterBufferEmittedCount);
        if (total !== undefined && frames) held = { at: now, total, frames };
      } else if (s.type === "candidate-pair" && s.nominated === true) rtt = num(s.currentRoundTripTime) ?? rtt;
    });
    const delay = held && this.delay(held);
    if (exact !== undefined) return exact;
    return delay === undefined ? undefined : Math.trunc(now - delay - (rtt * 1000) / 2);
  }

  /** How long recent frames were held, in ms. */
  private delay(held: Held): number {
    if (this.last && (held.frames < this.last.frames || held.total < this.last.total)) this.from = this.last = undefined;
    if (!this.from || !this.last) this.from = this.last = held;
    else if (held.at - this.last.at >= WINDOW_MS) {
      this.from = this.last;
      this.last = held;
    }
    const frames = held.frames - this.from.frames;
    // No new frame since (or the first reading): the average so far.
    return frames > 0 ? ((held.total - this.from.total) / frames) * 1000 : (held.total / held.frames) * 1000;
  }
}
