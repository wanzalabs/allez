import { Emitter } from "../emitter.js";
import type { LayerId, MediaSetPreferenceRequestPriority, Track, ViewSize } from "../protocol/generated/index.js";
import { keyOf } from "./track-list.js";
import { ViewTracker } from "./views.js";

/** What a remote track asks of the room. */
export interface RemoteTrackHost {
  sendVisibility(track: RemoteTrack): Promise<void>;
  sendPreference(track: RemoteTrack): Promise<void>;
  unsubscribe(track: RemoteTrack): Promise<void>;
  /** Shared per publisher and source, so it survives their republish. */
  preferenceOf(key: string): { maxLayer?: LayerId; priority: MediaSetPreferenceRequestPriority };
}

/** A remote track's events. */
export type RemoteTrackEvents = {
  /** A new browser track to play (after a reconnect resubscribed). */
  media: MediaStreamTrack;
  /** The simulcast layer you get now (null: none, such as while hidden). */
  layer: LayerId | null;
  /** Paused, orientation or layers changed. */
  updated: Track;
  /** No longer received (unpublished, unsubscribed, or the room ended). */
  ended: undefined;
};

/**
 * A track you receive. The same object for as long as you're subscribed,
 * across your reconnects (its browser track may be replaced: listen to
 * `media`, or use `attach`, which follows it).
 */
export class RemoteTrack extends Emitter<RemoteTrackEvents> {
  /** @internal The server's consumer, while subscribed on this connection. */
  consumerId: string | undefined;
  private media: MediaStreamTrack | undefined;
  private mediaStream: MediaStream | undefined;
  private current: LayerId | null | undefined;
  private done = false;
  /** @internal What the views report (undefined: not yet). */
  visible: boolean | undefined;
  /** @internal */
  size: ViewSize | undefined;
  private readonly views: ViewTracker;

  constructor(
    private readonly host: RemoteTrackHost,
    /** What the server says about it. */
    public info: Track,
  ) {
    super();
    this.views = new ViewTracker((visible, size) => void this.setVisible(visible, size).catch(() => undefined));
  }

  get trackId(): string {
    return this.info.track_id;
  }

  /** Who publishes it. */
  get owner(): string {
    return this.info.owner;
  }

  get source(): Track["source"] {
    return this.info.source;
  }

  get kind(): "audio" | "video" {
    return this.info.kind as "audio" | "video";
  }

  /** The publisher muted it. */
  get paused(): boolean {
    return this.info.paused;
  }

  get orientation(): Track["orientation"] {
    return this.info.orientation;
  }

  /** The browser track (undefined until subscribed). */
  get mediaTrack(): MediaStreamTrack | undefined {
    return this.media;
  }

  /** A stream with the browser track, for `srcObject`. */
  get stream(): MediaStream | undefined {
    if (!this.media) return undefined;
    if (!this.mediaStream || this.mediaStream.getTracks()[0] !== this.media) this.mediaStream = new MediaStream([this.media]);
    return this.mediaStream;
  }

  /** The simulcast layer you get now, as the server last said. */
  get layer(): LayerId | null | undefined {
    return this.current;
  }

  get ended(): boolean {
    return this.done;
  }

  /** @internal */
  get key(): string {
    return keyOf(this.info);
  }

  /**
   * Play it in `element` and keep it there across reconnects. For video,
   * the element's visibility and size pick the quality (a hidden tile gets
   * no video). Returns a function that detaches.
   */
  attach(element: HTMLMediaElement): () => void {
    const play = () => {
      if (element.srcObject !== this.stream) element.srcObject = this.stream ?? null;
    };
    play();
    const offMedia = this.on("media", play);
    const unview = this.kind === "video" ? this.views.add(element) : () => undefined;
    return () => {
      offMedia();
      unview();
      if (element.srcObject === this.mediaStream) element.srcObject = null;
    };
  }

  /** Report how it's shown (for custom rendering; `attach` does this for you). Size in device pixels. */
  setVisible(visible: boolean, size?: ViewSize): Promise<void> {
    this.visible = visible;
    if (size) this.size = size;
    return this.host.sendVisibility(this);
  }

  /** Receive at most `layer` (undefined: no cap). Kept for this publisher's camera or screen, even if they republish. */
  setMaxLayer(layer: LayerId | undefined): Promise<void> {
    const p = this.host.preferenceOf(this.key);
    if (layer) p.maxLayer = layer;
    else delete p.maxLayer;
    return this.host.sendPreference(this);
  }

  /** How much it matters when bandwidth is short. */
  setPriority(priority: MediaSetPreferenceRequestPriority): Promise<void> {
    this.host.preferenceOf(this.key).priority = priority;
    return this.host.sendPreference(this);
  }

  /** Stop receiving it. */
  unsubscribe(): Promise<void> {
    return this.host.unsubscribe(this);
  }

  /** @internal */
  setMedia(consumerId: string, track: MediaStreamTrack): void {
    this.consumerId = consumerId;
    if (this.media === track) return;
    this.media = track;
    this.emit("media", track);
  }

  /** @internal */
  setLayer(layer: LayerId | null): void {
    if (this.current === layer) return;
    this.current = layer;
    this.emit("layer", layer);
  }

  /** @internal */
  setInfo(info: Track): void {
    this.info = info;
    this.emit("updated", info);
  }

  /** @internal */
  end(): void {
    if (this.done) return;
    this.done = true;
    this.consumerId = undefined;
    this.views.dispose();
    this.emit("ended", undefined);
  }
}
