import { AllezError } from "../errors.js";
import type { LayerId, MediaProduceRequest, Orientation } from "../protocol/generated/index.js";
import type { ServerCommand, ServerEvent, SignalClient } from "../signal.js";
import { LocalTrack, type LocalTrackHost, layerSizes, orientationOf } from "./local-track.js";
import { CAMERA_LAYERS, type MediaSession } from "./session.js";

/** How to publish a track. */
export interface PublishOptions {
  /** What it is (default: `microphone` for audio, `camera` for video). */
  source?: MediaProduceRequest["source"];
  /** Send three simulcast layers (default: on for cameras). */
  simulcast?: boolean;
  /** Start muted. */
  muted?: boolean;
  /** Portrait or landscape (default: from the capture size). */
  orientation?: Orientation;
}

const LAYER_INDEX: Record<LayerId, number> = { r0: 0, r1: 1, r2: 2 };

/** Your published tracks in one room, kept across reconnects. */
export class Publisher implements LocalTrackHost {
  private session: MediaSession | undefined;
  private signal: SignalClient | undefined;
  private readonly tracks: LocalTrack[] = [];

  constructor(private readonly changed: () => void = () => undefined) {}

  /** What you publish now. */
  get local(): readonly LocalTrack[] {
    return this.tracks;
  }

  /** A new connection (with its own media session); republish after a reconnect. */
  attach(signal: SignalClient, session: MediaSession, reconnect: boolean): void {
    this.signal = signal;
    this.session = session;
    signal.onCommand((c) => this.onCommand(signal, c));
    if (reconnect && this.tracks.length > 0) void this.republish(this.session);
  }

  /** The connection ended for good. */
  detach(): void {
    this.session = undefined;
    this.signal = undefined;
    const had = this.tracks.length > 0;
    for (const t of this.tracks.splice(0)) t.setStopped();
    if (had) this.changed();
  }

  async publish(track: MediaStreamTrack, options: PublishOptions = {}): Promise<LocalTrack> {
    const session = this.session;
    if (!session) throw new AllezError("not connected");
    const source = options.source ?? (track.kind === "audio" ? "microphone" : "camera");
    const simulcast = track.kind === "video" && (options.simulcast ?? source === "camera");
    const trackId = await this.produce(session, track, source, simulcast, options.muted ?? false, options.orientation);
    const local = new LocalTrack(this, source, track, trackId, simulcast, options.muted ?? false);
    this.tracks.push(local);
    this.changed();
    return local;
  }

  private produce(session: MediaSession, track: MediaStreamTrack, source: MediaProduceRequest["source"], simulcast: boolean, muted: boolean, orientation?: Orientation): Promise<string> {
    const layers = simulcast ? layerSizes(track, CAMERA_LAYERS.map((l) => l.scaleResolutionDownBy ?? 1)) : undefined;
    const orient = orientation ?? orientationOf(track);
    return session.produce(track, { source, paused: muted, ...(orient ? { orientation: orient } : {}), ...(layers ? { layers } : {}) }, simulcast ? [...CAMERA_LAYERS] : undefined);
  }

  /** After a reconnect the server lost our producers: send each track again (new ids). */
  private async republish(session: MediaSession): Promise<void> {
    for (const t of [...this.tracks]) {
      try {
        const id = await this.produce(session, t.mediaTrack, t.source, t.simulcast, t.muted);
        if (this.session === session) t.setPublished(id);
      } catch (e) {
        console.warn(`allez: couldn't republish ${t.source}`, e);
      }
    }
  }

  async muteTrack(track: LocalTrack, muted: boolean): Promise<void> {
    const signal = this.need();
    await signal.request(muted ? "media.pause" : "media.resume", { track_id: track.trackId });
    this.session?.setPaused(track.trackId, muted);
    track.setMuted(muted);
  }

  async replaceTrack(track: LocalTrack, next: MediaStreamTrack): Promise<void> {
    if (next.kind !== track.kind) throw new AllezError(`can't replace ${track.kind} with ${next.kind}`);
    await this.session?.replace(track.trackId, next);
    track.setMedia(next);
    const orientation = orientationOf(next);
    if (orientation) await this.orientTrack(track, orientation);
  }

  async orientTrack(track: LocalTrack, orientation: "portrait" | "landscape"): Promise<void> {
    await this.need().request("media.set_orientation", { track_id: track.trackId, orientation });
  }

  statsOf(track: LocalTrack): Promise<RTCStatsReport | undefined> {
    return this.session ? this.session.producerStats(track.trackId) : Promise.resolve(undefined);
  }

  async stopTrack(track: LocalTrack): Promise<void> {
    const signal = this.signal;
    if (signal && !signal.closed) {
      try {
        await signal.request("media.unpublish", { track_id: track.trackId });
      } catch {
        // It goes anyway.
      }
    }
    this.drop(track);
  }

  private drop(track: LocalTrack): void {
    this.session?.close(track.trackId);
    const i = this.tracks.indexOf(track);
    if (i >= 0) this.tracks.splice(i, 1);
    track.setStopped();
    if (i >= 0) this.changed();
  }

  /** The server's say over what we send. */
  onEvent(event: ServerEvent): void {
    switch (event.type) {
      case "media.send_layers":
        void this.session?.setMaxLayer(event.payload.track_id, LAYER_INDEX[event.payload.max_layer] ?? 2);
        break;
      case "media.muted":
        for (const t of this.tracks.filter((t) => t.kind === event.payload.kind)) {
          this.session?.setPaused(t.trackId, true);
          t.setMuted(true);
        }
        break;
      case "track.unpublished": {
        // Ours, closed by the server (a demotion, a moderator).
        const t = this.tracks.find((t) => t.trackId === event.payload.track_id);
        if (t) this.drop(t);
        break;
      }
      default:
        break;
    }
  }

  private onCommand(signal: SignalClient, command: ServerCommand): void {
    if (command.type === "media.stop") {
      for (const t of this.tracks.filter((t) => command.payload.track_ids.includes(t.trackId))) this.drop(t);
      signal.answer(command.id);
    }
  }

  private need(): SignalClient {
    if (!this.signal || this.signal.closed) throw new AllezError("not connected");
    return this.signal;
  }
}
