import { Emitter } from "../emitter.js";
import { type SendCounters, type SendStats, summarize } from "./send-stats.js";
import type { Layer, MediaProduceRequest, Orientation } from "../protocol/generated/index.js";

/** What a local track asks of its room. */
export interface LocalTrackHost {
  muteTrack(track: LocalTrack, muted: boolean): Promise<void>;
  replaceTrack(track: LocalTrack, next: MediaStreamTrack): Promise<void>;
  orientTrack(track: LocalTrack, orientation: Orientation): Promise<void>;
  stopTrack(track: LocalTrack): Promise<void>;
  statsOf(track: LocalTrack): Promise<RTCStatsReport | undefined>;
}

/** A local track's events. */
export type LocalTrackEvents = {
  /** The server gave it a new id (after a reconnect republished it). */
  published: string;
  /** Muted or unmuted (by you, or a moderator). */
  muted: boolean;
  /** No longer published. */
  stopped: undefined;
  /** A different browser track is sent now (`replace`). */
  media: MediaStreamTrack;
};

/** Portrait or landscape, from a video track's capture size. */
export function orientationOf(track: MediaStreamTrack): Orientation | undefined {
  if (track.kind !== "video") return undefined;
  const { width, height } = track.getSettings();
  if (!width || !height) return undefined;
  return height > width ? "portrait" : "landscape";
}

/** Each simulcast layer's size, from the capture size and the scale factors. */
export function layerSizes(track: MediaStreamTrack, scales: readonly number[]): Layer[] | undefined {
  const { width, height } = track.getSettings();
  if (!width || !height) return undefined;
  return scales.map((scale, i) => ({ id: `r${i}` as Layer["id"], width: Math.floor(width / scale), height: Math.floor(height / scale) }));
}

/**
 * A track you publish: camera, microphone, screen. The same object for as
 * long as it's published, across reconnects (its server id may change).
 */
export class LocalTrack extends Emitter<LocalTrackEvents> {
  /** The server's id for this track (changes if a reconnect republishes it). */
  trackId: string;
  private isMuted: boolean;
  private stopped = false;

  constructor(
    private readonly host: LocalTrackHost,
    /** What it is. */
    readonly source: MediaProduceRequest["source"],
    /** The browser track being sent. */
    public mediaTrack: MediaStreamTrack,
    trackId: string,
    /** Sent with simulcast layers. */
    readonly simulcast: boolean,
    muted: boolean,
  ) {
    super();
    this.trackId = trackId;
    this.isMuted = muted;
  }

  /** `audio` or `video`. */
  get kind(): "audio" | "video" {
    return this.mediaTrack.kind as "audio" | "video";
  }

  /** Whether it's muted (nothing is sent). */
  get muted(): boolean {
    return this.isMuted;
  }

  /** Whether it's still published. */
  get published(): boolean {
    return !this.stopped;
  }

  /** Stop sending (the others see it paused). */
  mute(): Promise<void> {
    return this.host.muteTrack(this, true);
  }

  /** Send again. Refused while a moderator keeps you muted. */
  unmute(): Promise<void> {
    return this.host.muteTrack(this, false);
  }

  /** Send another capture instead (a different camera or mic), without renegotiating. */
  replace(next: MediaStreamTrack): Promise<void> {
    return this.host.replaceTrack(this, next);
  }

  /** Tell viewers the video is portrait or landscape (when the device rotates). */
  setOrientation(orientation: Orientation): Promise<void> {
    return this.host.orientTrack(this, orientation);
  }

  /**
   * What it sends now: bitrate, frame rate, size, packet loss, latency and
   * whether quality is being lowered. Rates are since the last call (the
   * first call reports 0 kbps); call it every second or two.
   */
  async stats(): Promise<SendStats | undefined> {
    const report = await this.host.statsOf(this);
    if (!report) return undefined;
    const { stats, counters } = summarize(report, this.counters);
    this.counters = counters;
    return stats;
  }

  private counters: SendCounters | undefined;

  /** Unpublish (the capture keeps running; stop it yourself if you're done with it). */
  stop(): Promise<void> {
    return this.host.stopTrack(this);
  }

  /** @internal */
  setMuted(muted: boolean): void {
    if (this.isMuted === muted) return;
    this.isMuted = muted;
    this.emit("muted", muted);
  }

  /** @internal */
  setMedia(next: MediaStreamTrack): void {
    if (this.mediaTrack === next) return;
    this.mediaTrack = next;
    this.emit("media", next);
  }

  /** @internal */
  setPublished(trackId: string): void {
    this.trackId = trackId;
    // A new producer starts its counters from zero.
    this.counters = undefined;
    this.emit("published", trackId);
  }

  /** @internal */
  setStopped(): void {
    if (this.stopped) return;
    this.stopped = true;
    this.emit("stopped", undefined);
  }
}
