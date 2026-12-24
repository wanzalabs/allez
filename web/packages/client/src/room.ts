import { ServerClock } from "./clock.js";
import { Emitter } from "./emitter.js";
import { AllezError, ServerError } from "./errors.js";
import { RoomData } from "./data/data.js";
import { RoomFeatures, type Speakers } from "./features/features.js";
import type { Envelope, Meta, Participant, Requests, RequestType, RoomCounts, RoomInfo, RoomJoinResult, SelfInfo, Track } from "./protocol/generated/index.js";
import type { LocalTrack } from "./media/local-track.js";
import type { PublishOptions } from "./media/publisher.js";
import type { RemoteTrack } from "./media/remote-track.js";
import { RoomMedia } from "./media/room-media.js";
import { Keepalive } from "./keepalive.js";
import { backoff, FINAL_CLOSE_CODES, sleep } from "./reconnect.js";
import type { ConnectionState, EndReason, RoomEvents, RoomOptions } from "./room-types.js";
import { type ServerEvent, SignalClient } from "./signal.js";
import { SDK_VERSION } from "./version.js";
import { deviceId } from "./device-id.js";

/** A reconnect refused with one of these is final. */
const REFUSED = new Set(["unauthorized", "forbidden", "room_closed"]);

/**
 * One room: join with a token, stay connected (keepalive, reconnect with
 * resume, token renewal), track who's here, send requests, hear events.
 *
 * ```ts
 * const room = new Room({ url, token: () => fetch("/api/token").then((r) => r.text()) });
 * room.on("chat.message", (m) => console.log(m.from, m.text));
 * await room.connect();
 * ```
 */
export class Room extends Emitter<RoomEvents> {
  /** The server's clock, from the keepalive pings (kept across reconnects). */
  readonly clock = new ServerClock();

  private signal: SignalClient | undefined;
  private connection: ConnectionState = "idle";
  private readonly keepalive: Keepalive;
  private people = new Map<string, Participant>();
  private me: SelfInfo | undefined;
  private info: RoomInfo | undefined;
  private sessionId: string | undefined;
  private rev = 0;
  /** Set when the server says why it's letting go (kicked, ended) or we leave. */
  private ending: EndReason | undefined;
  private readonly device: string;
  private wakeReconnect: (() => void) | undefined;
  private readonly onOnline = () => this.wakeReconnect?.();
  private readonly media: RoomMedia;
  private readonly features: RoomFeatures;
  /** Data topics: high-rate samples (sensors, game state). */
  readonly data: RoomData;

  constructor(private readonly options: RoomOptions) {
    super();
    this.device = options.deviceId ?? deviceId();
    this.keepalive = new Keepalive(this.clock, options, () => this.token());
    this.media = new RoomMedia(options.mediaDevice, () => this.me?.user_id, options.autoSubscribe ?? true, {
      tracks: () => this.emit("tracks", this.media.tracks.all),
      remote: (t) => this.emit("track", t),
      local: () => this.emit("localTracks", this.media.publisher.local),
      remotes: () => this.emit("remoteTracks", this.media.subscriber.remote),
    });
    const port = { selfId: () => this.me?.user_id, request: this.request.bind(this) as Room["request"], untilConnected: (ms: number) => this.untilConnected(ms) };
    this.features = new RoomFeatures(port, (t, p) => this.emit(t, p as RoomEvents[typeof t]));
    this.data = new RoomData({
      ...port,
      clock: this.clock,
      who: (idx) => (this.me?.idx === idx ? this.me.user_id : [...this.people.values()].find((p) => p.idx === idx)?.user_id),
      frameTime: (trackId) => this.media.subscriber.frameTime(trackId, () => this.clock.nowMs()),
      // No WebRTC (Node, tests): the WebSocket only.
      media: () => (options.dataChannels === false || (!options.mediaDevice && typeof RTCPeerConnection === "undefined") ? undefined : this.media.current),
    });
  }

  /** Room chat. */
  get chat(): RoomFeatures["chat"] {
    return this.features.chat;
  }

  /** Shared room state (keys everyone sees). */
  get sharedState(): RoomFeatures["state"] {
    return this.features.state;
  }

  /** Co-hosting: requests, invitations, answers. */
  get cohost(): RoomFeatures["cohost"] {
    return this.features.cohost;
  }

  /** Roles, kick, mute, end the room. */
  get moderation(): RoomFeatures["moderation"] {
    return this.features.moderation;
  }

  /** Who is talking now. */
  get speakers(): Speakers {
    return this.features.speakers;
  }

  /** How many watch and co-host. */
  get counts(): RoomCounts | undefined {
    return this.features.counts;
  }

  /**
   * Change your name, metadata or both; everyone gets `participant.updated`. `meta` replaces all
   * of it. Needs `self:update` in your token's `caps`, or it's `forbidden`.
   */
  async updateSelf(changes: { name?: string; meta?: Meta }): Promise<void> {
    await this.request("participant.update", changes);
  }

  /** Resolves once connected (at once if already); rejects after `timeoutMs` or if the room ends. */
  untilConnected(timeoutMs: number): Promise<void> {
    // A closed signal not yet noticed still says "connected": wait for the reconnect.
    if (this.connection === "connected" && this.signal && !this.signal.closed) return Promise.resolve();
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => done(new AllezError("not connected")), timeoutMs);
      const off = this.on("state", (s) => {
        if (s === "connected") done();
        else if (s === "disconnected" || s === "idle") done(new AllezError("not connected"));
      });
      const done = (e?: Error) => {
        clearTimeout(timer);
        off();
        if (e) reject(e);
        else resolve();
      };
    });
  }

  /** Every published track in the room (audio, video, data), by id. */
  get tracks(): ReadonlyMap<string, Track> {
    return this.media.tracks.all;
  }

  /** What you publish now. */
  get localTracks(): readonly LocalTrack[] {
    return this.media.publisher.local;
  }

  /** What you receive now. */
  get remoteTracks(): readonly RemoteTrack[] {
    return this.media.subscriber.remote;
  }

  /** Receive a published audio or video track (with `autoSubscribe` on, this happens by itself). */
  subscribe(trackId: string): Promise<RemoteTrack> {
    return this.media.subscriber.subscribe(trackId);
  }

  /** Data saving: the best quality level allowed for everything you receive (0: none; 2: never better than level 2; 5: data only). The level you get comes as `subscription.level`. */
  async setDataSaver(maxLevel: number): Promise<void> {
    await this.request("media.set_data_saver", { max_level: maxLevel });
  }

  /**
   * Publish a captured track (see `captureCamera`, `captureMicrophone`,
   * `captureScreen`). Cameras send three simulcast layers. The returned
   * track stays published across reconnects.
   */
  publish(track: MediaStreamTrack, options?: PublishOptions): Promise<LocalTrack> {
    return this.media.publisher.publish(track, options);
  }

  /** Who is in the room (yourself included), by user id. */
  get participants(): ReadonlyMap<string, Participant> {
    return this.people;
  }

  /** You, as the room sees you. */
  get self(): SelfInfo | undefined {
    return this.me;
  }

  /** The room (id, policy). */
  get room(): RoomInfo | undefined {
    return this.info;
  }

  /** The session id the server gave this join (it survives a resume). */
  get session(): string | undefined {
    return this.sessionId;
  }

  /** The last room revision applied. */
  get revision(): number {
    return this.rev;
  }

  /** Where the connection is. */
  get state(): ConnectionState {
    return this.connection;
  }

  /** Whether joined now. */
  get connected(): boolean {
    return this.connection === "connected";
  }

  /** Connect and join. Rejects with a `ServerError` if the server refuses (bad token, room full, banned); a first join isn't retried. */
  async connect(): Promise<RoomJoinResult> {
    if (this.connection === "connecting" || this.connection === "connected" || this.connection === "reconnecting") throw new AllezError(`already ${this.connection}`);
    this.ending = undefined;
    this.sessionId = undefined;
    this.setState("connecting");
    try {
      const result = await this.join(false);
      globalThis.addEventListener?.("online", this.onOnline);
      return result;
    } catch (e) {
      this.setState("idle");
      throw e;
    }
  }

  /** Send any protocol request (typed by its message type). */
  request<T extends RequestType>(type: T, payload: Requests[T]["request"]): Promise<Requests[T]["result"]> {
    if (!this.signal || this.signal.closed) return Promise.reject(new AllezError("not connected"));
    return this.signal.request(type, payload);
  }

  /** Leave the room (the server tells the others at once). No reconnect follows. */
  async leave(): Promise<void> {
    this.ending = "left";
    this.wakeReconnect?.();
    const signal = this.signal;
    if (signal && !signal.closed) {
      try {
        await signal.request("room.leave", {});
      } catch {
        // Leaving anyway.
      }
      signal.close(1000, "left");
    }
  }

  private setState(state: ConnectionState): void {
    if (this.connection === state) return;
    this.connection = state;
    this.emit("state", state);
  }

  private async token(): Promise<string> {
    return typeof this.options.token === "string" ? this.options.token : this.options.token();
  }

  /** One connect and `room.join`, resuming the session when `resume`. */
  private async join(resume: boolean): Promise<RoomJoinResult> {
    const signal = await SignalClient.connect(this.options.url, { requestTimeoutMs: this.options.requestTimeoutMs, WebSocket: this.options.WebSocket });
    try {
      const token = await this.token();
      const result = await signal.request("room.join", {
        token,
        device_id: this.device,
        client: { sdk: "web", sdk_version: SDK_VERSION, platform: "web" },
        ...(resume && this.sessionId ? { resume: { session_id: this.sessionId, rev: this.rev } } : {}),
      });
      this.signal = signal;
      this.sessionId = result.session_id;
      this.me = result.self;
      this.info = result.room;
      signal.onEvent((e) => this.onEvent(e));
      void signal.whenClosed().then((code) => this.onClosed(signal, code));
      this.media.attach(signal, resume);
      this.setState("connected");
      this.keepalive.start(signal, token);
      this.apply(result);
      this.emit("joined", result);
      return result;
    } catch (e) {
      signal.close();
      throw e;
    }
  }

  /** A join's state: replay the diff of what was missed, or take the snapshot. */
  private apply(result: RoomJoinResult): void {
    if (result.resumed && result.diff) {
      for (const env of result.diff) this.replay(env);
      this.media.start(undefined);
      void this.data.onJoined(undefined, this.info?.policy.data_tracks);
      return;
    }
    const snap = result.snapshot;
    this.rev = snap?.rev ?? this.rev;
    this.people = new Map((snap?.participants ?? []).map((p) => [p.user_id, p]));
    this.emit("participants", this.people);
    if (snap) this.features.reset(snap);
    this.media.start(snap);
    void this.data.onJoined(snap?.data, this.info?.policy.data_tracks);
  }

  private replay(env: Envelope): void {
    this.onEvent({ type: env.t, payload: env.d } as unknown as ServerEvent);
  }

  private onEvent(event: ServerEvent): void {
    // A state change's `rev` is the key's; the room's is `room_rev`.
    const p = event.payload as { rev?: unknown; room_rev?: unknown };
    const rev = p.room_rev ?? p.rev;
    if (typeof rev === "number" && rev > this.rev) this.rev = rev;
    switch (event.type) {
      case "participant.joined":
        this.people.set(event.payload.participant.user_id, event.payload.participant);
        this.emit("participants", this.people);
        break;
      case "participant.left":
        this.people.delete(event.payload.user_id);
        this.emit("participants", this.people);
        break;
      case "participant.updated":
        this.update(event.payload.user_id, event.payload.changes);
        break;
      case "participant.reconnecting":
      case "participant.reconnected":
        this.update(event.payload.user_id, { reconnecting: event.type === "participant.reconnecting" });
        break;
      case "role.changed":
        this.update(event.payload.user_id, { role: event.payload.role });
        if (this.me && event.payload.user_id === this.me.user_id) this.me = { ...this.me, role: event.payload.role, caps: event.payload.caps };
        break;
      case "auth.expiring":
        void this.keepalive.renew();
        break;
      case "room.kicked":
        this.ending = "kicked";
        break;
      case "room.ended":
        this.ending = "ended";
        break;
      default:
        break;
    }
    this.media.onEvent(event);
    this.features.onEvent(event);
    this.data.onEvent(event);
    (this.emit as (type: string, payload: unknown) => void)(event.type, event.payload);
  }

  private update(userId: string, changes: Partial<Participant>): void {
    const p = this.people.get(userId);
    if (!p) return;
    this.people.set(userId, { ...p, ...changes });
    this.emit("participants", this.people);
  }

  private onClosed(signal: SignalClient, closeCode: number | undefined): void {
    if (this.signal !== signal) return;
    this.keepalive.stop();
    this.signal = undefined;
    const final = closeCode === undefined ? undefined : FINAL_CLOSE_CODES.get(closeCode);
    if (this.ending || final) {
      this.finish(this.ending ?? final ?? "lost", closeCode);
      return;
    }
    void this.reconnect(closeCode);
  }

  /** Try to rejoin (resuming the session) for the server's grace period. */
  private async reconnect(lastCode: number | undefined): Promise<void> {
    this.setState("reconnecting");
    const deadline = Date.now() + (this.options.reconnect?.graceMs ?? 30_000);
    for (let attempt = 0; Date.now() < deadline; attempt++) {
      const wait = sleep(Math.min(backoff(attempt, this.options.reconnect), Math.max(0, deadline - Date.now())));
      this.wakeReconnect = wait.wake;
      await wait.done;
      this.wakeReconnect = undefined;
      if (this.ending) return this.finish(this.ending, lastCode);
      try {
        await this.join(true);
        return;
      } catch (e) {
        if (e instanceof ServerError && REFUSED.has(e.code)) return this.finish("refused", lastCode, e.message);
      }
    }
    this.finish("lost", lastCode, "couldn't reconnect in time");
  }

  private finish(reason: EndReason, closeCode?: number, message?: string): void {
    this.media.detach();
    this.data.detach();
    this.keepalive.stop();
    globalThis.removeEventListener?.("online", this.onOnline);
    this.setState("disconnected");
    this.emit("disconnected", { reason, ...(closeCode === undefined ? {} : { closeCode }), ...(message ? { message } : {}) });
  }
}
