import { AllezError, ServerError } from "../errors.js";
import type { LayerId, MediaSetPreferenceRequestPriority } from "../protocol/generated/index.js";
import type { ServerEvent, SignalClient } from "../signal.js";
import { RemoteTrack, type RemoteTrackHost } from "./remote-track.js";
import type { MediaSession } from "./session.js";
import type { TrackList } from "./track-list.js";

type Preference = { maxLayer?: LayerId; priority: MediaSetPreferenceRequestPriority };

/**
 * What you receive. Subscriptions are kept across your reconnects (same
 * `RemoteTrack` objects, resubscribed on the new connection); caps and
 * priorities are kept per publisher and source.
 */
export class Subscriber implements RemoteTrackHost {
  private session: MediaSession | undefined;
  private signal: SignalClient | undefined;
  private ready = false;
  private background = false;
  private readonly remotes = new Map<string, RemoteTrack>();
  private readonly prefs = new Map<string, Preference>();
  private readonly onVisibility = () => this.setBackground(globalThis.document?.visibilityState === "hidden");

  constructor(
    private readonly tracks: TrackList,
    private readonly selfId: () => string | undefined,
    private readonly autoSubscribe: boolean,
    private readonly added: (track: RemoteTrack) => void,
    private readonly changed: () => void = () => undefined,
  ) {
    globalThis.document?.addEventListener?.("visibilitychange", this.onVisibility);
  }

  /** What you receive now. */
  get remote(): readonly RemoteTrack[] {
    return [...this.remotes.values()];
  }

  /** When the frame on screen of `trackId` was captured (server clock; undefined if unknown). */
  async frameTime(trackId: string, now: () => number): Promise<number | undefined> {
    const consumerId = this.remotes.get(trackId)?.consumerId;
    return consumerId ? this.session?.frameTime(consumerId, now).catch(() => undefined) : undefined;
  }

  /** A new connection: subscriptions wait for `start` (after the join's state is applied). */
  attach(signal: SignalClient, session: MediaSession): void {
    this.ready = false;
    this.signal = signal;
    this.session = session;
    for (const r of this.remotes.values()) r.consumerId = undefined;
  }

  /** The track list is current: resubscribe what we had, and auto-subscribe the rest. */
  start(): void {
    this.ready = true;
    for (const r of [...this.remotes.values()]) {
      const now = this.tracks.byKey(r.key);
      if (!now) {
        this.drop(r);
        continue;
      }
      if (now.track_id !== r.trackId) {
        this.remotes.delete(r.trackId);
        this.remotes.set(now.track_id, r);
      }
      r.info = now;
      void this.consume(r).catch((e: unknown) => console.warn(`allez: couldn't resubscribe ${r.key}`, e));
    }
    if (this.autoSubscribe) for (const t of this.tracks.all.values()) this.auto(t.track_id);
  }

  /** The connection ended for good. */
  detach(): void {
    this.ready = false;
    this.session = undefined;
    this.signal = undefined;
    for (const r of [...this.remotes.values()]) this.drop(r);
  }

  /** Receive `trackId` (resolves at once if already subscribed). */
  async subscribe(trackId: string): Promise<RemoteTrack> {
    const existing = this.remotes.get(trackId);
    if (existing) return existing;
    const info = this.tracks.get(trackId);
    if (!info) throw new AllezError(`no track ${trackId}`);
    if (info.kind === "data") throw new AllezError("data tracks are received with the data API");
    const session = this.session;
    if (!session) throw new AllezError("not connected");
    const remote = new RemoteTrack(this, info);
    this.remotes.set(trackId, remote);
    try {
      await this.consume(remote);
    } catch (e) {
      // The connection dropped meanwhile: it's resubscribed on the next one.
      const reconnecting = !(e instanceof ServerError) && this.session !== session && this.session !== undefined;
      if (!reconnecting) {
        this.drop(remote);
        throw e;
      }
    }
    this.added(remote);
    this.changed();
    return remote;
  }

  private async consume(remote: RemoteTrack): Promise<void> {
    const session = this.session;
    if (!session || !this.ready) return;
    const { consumerId, track } = await session.consume(remote.trackId);
    if (session !== this.session || remote.ended) {
      void session.unconsume(consumerId).catch(() => undefined);
      return;
    }
    remote.setMedia(consumerId, track);
    const p = this.prefs.get(remote.key);
    if (p && (p.maxLayer || p.priority !== "normal")) await this.sendPreference(remote).catch(() => undefined);
    if (remote.visible !== undefined) await this.sendVisibility(remote).catch(() => undefined);
  }

  private auto(trackId: string): void {
    const t = this.tracks.get(trackId);
    if (!t || t.kind === "data" || t.owner === this.selfId() || this.remotes.has(trackId)) return;
    this.subscribe(trackId).catch((e: unknown) => console.warn(`allez: couldn't subscribe to ${t.owner}/${t.source}`, e));
  }

  onEvent(event: ServerEvent): void {
    switch (event.type) {
      case "track.published":
        if (this.ready && this.autoSubscribe) this.auto(event.payload.track.track_id);
        break;
      case "track.unpublished": {
        const r = this.remotes.get(event.payload.track_id);
        if (r) this.drop(r);
        break;
      }
      case "track.updated": {
        const r = this.remotes.get(event.payload.track_id);
        const t = this.tracks.get(event.payload.track_id);
        if (r && t) r.setInfo(t);
        break;
      }
      case "participant.left":
        for (const r of [...this.remotes.values()]) if (r.owner === event.payload.user_id) this.drop(r);
        break;
      case "subscription.layer":
        for (const r of this.remotes.values()) if (r.consumerId === event.payload.consumer_id) r.setLayer(event.payload.layer);
        break;
      default:
        break;
    }
  }

  async unsubscribe(remote: RemoteTrack): Promise<void> {
    const consumer = remote.consumerId;
    this.drop(remote);
    if (consumer) await this.session?.unconsume(consumer).catch(() => undefined);
  }

  private drop(remote: RemoteTrack): void {
    const listed = this.remotes.get(remote.trackId) === remote;
    if (listed) this.remotes.delete(remote.trackId);
    remote.end();
    if (listed) this.changed();
  }

  preferenceOf(key: string): Preference {
    let p = this.prefs.get(key);
    if (!p) {
      p = { priority: "normal" };
      this.prefs.set(key, p);
    }
    return p;
  }

  sendPreference(remote: RemoteTrack): Promise<void> {
    const p = this.preferenceOf(remote.key);
    return this.send(remote, "media.set_preference", (consumer_id) => ({ consumer_id, ...(p.maxLayer ? { max_layer: p.maxLayer } : {}), priority: p.priority }));
  }

  sendVisibility(remote: RemoteTrack): Promise<void> {
    return this.send(remote, "media.set_visibility", (consumer_id) => ({ consumer_id, visible: (remote.visible ?? true) && !this.background, ...(remote.size ? { size: remote.size } : {}) }));
  }

  /** Send if subscribed now (otherwise it's applied on resubscribe); once more after a rate limit. */
  private async send(remote: RemoteTrack, type: "media.set_preference" | "media.set_visibility", payload: (consumerId: string) => Record<string, unknown>): Promise<void> {
    for (let attempt = 0; ; attempt++) {
      const consumer = remote.consumerId;
      const signal = this.signal;
      if (!consumer || !signal || signal.closed) return;
      try {
        await (signal.request as (t: string, p: unknown) => Promise<unknown>)(type, payload(consumer));
        return;
      } catch (e) {
        if (!(e instanceof ServerError) || e.code !== "rate_limited" || attempt > 0) throw e;
        await new Promise((r) => setTimeout(r, e.retryAfterMs ?? 500));
      }
    }
  }

  /** The page was hidden or shown: hide or restore every video we report on. */
  private setBackground(background: boolean): void {
    if (background === this.background) return;
    this.background = background;
    for (const r of this.remotes.values()) if (r.visible !== undefined) void this.sendVisibility(r).catch(() => undefined);
  }

  dispose(): void {
    globalThis.document?.removeEventListener?.("visibilitychange", this.onVisibility);
  }
}
