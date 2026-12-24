import type { ServerClock } from "../clock.js";
import { Emitter } from "../emitter.js";
import type { RoomPort } from "../features/port.js";
import type { MediaSession } from "../media/session.js";
import type { DataTopicDecl } from "../protocol/generated/index.js";
import type { ServerEvent } from "../signal.js";
import { type CborValue, decode, encode, fromBase64, toBase64 } from "./cbor.js";
import { DataHistory } from "./history.js";

/** The sender index of samples the server writes (API publishes). */
export const SERVER_IDX = 65535;
/** Their `from`. */
export const SERVER_SENDER = "server";

/** One sample on a topic. */
export interface DataSample {
  /** Who sent it (a user id, or `server`). */
  from: string;
  /** The sender's sequence number. */
  seq: number;
  /** When it was taken, in server-clock ms. */
  ts: number;
  payload: CborValue;
}

/** A ranked aggregate entry. */
export interface RankedValue {
  user: string;
  value: number;
}

/** Data events, per topic. */
export type DataEvents = {
  /** Each sender's latest sample changed. */
  latest: { topic: string; latest: ReadonlyMap<string, DataSample> };
  /** The server's aggregates changed (sums, rankings). */
  aggregates: { topic: string; values: Record<string, unknown> };
};

/** What the data API needs from its room. */
export interface DataPort extends RoomPort {
  readonly clock: ServerClock;
  /** A sender index's user id. */
  who(idx: number): string | undefined;
  /** This connection's media (undefined: none, or DataChannels are off). */
  media(): MediaSession | undefined;
  /** When the frame on screen of `trackId` was captured (server clock; undefined if unknown). */
  frameTime(trackId: string): Promise<number | undefined>;
}

type Channel = { send(bytes: Uint8Array): void; readonly open: boolean; close(): void };

/** Sends samples on one topic. */
export class DataPublisher {
  private seq = 0;
  private closed = false;
  /** @internal */
  channel: Channel | undefined;

  /** @internal */
  constructor(
    private readonly data: RoomData,
    readonly topic: string,
    /** @internal */
    public topicId: number,
  ) {}

  /** Whether samples go over a DataChannel (else the WebSocket). */
  get overChannel(): boolean {
    return this.channel?.open ?? false;
  }

  /** Send one sample (any CBOR value: numbers, strings, objects, arrays, bytes). */
  async send(payload: unknown): Promise<void> {
    if (this.closed) throw new Error(`the ${this.topic} publisher is closed`);
    const frame = encode([0, this.topicId, ++this.seq, Math.round(this.data.port.clock.nowMs()), payload]);
    if (this.channel?.open) return this.channel.send(frame);
    await this.data.port.request("data.send", { topic: this.topic, samples: [toBase64(frame)] });
  }

  /** Stop publishing. */
  async close(): Promise<void> {
    if (this.closed) return;
    this.closed = true;
    this.data.forget(this);
    this.channel?.close();
    this.channel = undefined;
    await this.data.port.request("data.close", { topic: this.topic }).catch(() => undefined);
  }
}

class Topic {
  readonly listeners = new Set<(s: DataSample) => void>();
  latest = new Map<string, DataSample>();
  aggregates: Record<string, unknown> = {};
  readonly history = new DataHistory();
  subscribed = false;
  channel: { close(): void } | undefined;
  constructor(readonly name: string) {}
}

/**
 * Data topics: high-rate samples such as sensors or game
 * state. Topics are declared in the room policy; `latest` topics go over
 * DataChannels where WebRTC is available, everything else over the
 * WebSocket.
 */
export class RoomData extends Emitter<DataEvents> {
  private readonly topics = new Map<string, Topic>();
  private readonly publishers = new Map<string, DataPublisher>();
  private declared: Record<string, DataTopicDecl> = {};

  /** @internal */
  constructor(readonly port: DataPort) {
    super();
  }

  private topic(name: string): Topic {
    let t = this.topics.get(name);
    if (!t) {
      t = new Topic(name);
      this.topics.set(name, t);
    }
    return t;
  }

  /** Declared topics get ids in name order. */
  private topicIdOf(topic: string): number | undefined {
    const i = Object.keys(this.declared).sort().indexOf(topic);
    return i < 0 ? undefined : i;
  }

  /** Start publishing on `topic` (one publisher per topic; asking again returns it). */
  async publish(topic: string): Promise<DataPublisher> {
    const existing = this.publishers.get(topic);
    if (existing) return existing;
    const p = new DataPublisher(this, topic, this.topicIdOf(topic) ?? 0);
    await this.open(p);
    this.publishers.set(topic, p);
    return p;
  }

  private async open(p: DataPublisher): Promise<void> {
    const media = this.port.media();
    if (media && this.declared[p.topic]?.delivery === "latest" && this.topicIdOf(p.topic) !== undefined) {
      try {
        p.channel = await media.openData(p.topic);
        return;
      } catch (e) {
        console.warn(`allez: no DataChannel for ${p.topic}; using the WebSocket`, e);
      }
    }
    p.topicId = (await this.port.request("data.open", { topic: p.topic })).topic_id;
  }

  /** @internal */
  forget(p: DataPublisher): void {
    if (this.publishers.get(p.topic) === p) this.publishers.delete(p.topic);
  }

  /** Hear every sample on `topic`; returns a function that stops (the last one unsubscribes). */
  subscribe(topic: string, listener: (sample: DataSample) => void): () => void {
    const t = this.topic(topic);
    t.listeners.add(listener);
    if (t.listeners.size === 1 && !t.subscribed) void this.startTopic(t);
    return () => {
      if (!t.listeners.delete(listener) || t.listeners.size > 0) return;
      void this.stopTopic(t);
    };
  }

  /** Each sender's latest sample on `topic` (kept for subscribed topics, and from the join snapshot). */
  latest(topic: string): ReadonlyMap<string, DataSample> {
    return this.topic(topic).latest;
  }

  /** The server's aggregates on `topic`. */
  aggregates(topic: string): Record<string, unknown> {
    return this.topic(topic).aggregates;
  }

  /** Each sender's sample current at `ms` (server clock), from the last 10 s: to match data to a video frame. */
  at(topic: string, ms: number): ReadonlyMap<string, DataSample> {
    return this.topic(topic).history.at(ms);
  }

  /**
   * Each sender's sample that belongs to the video frame on screen now:
   * the newest one taken at or before the frame was captured. For data
   * drawn over a video, which the newest sample can run ahead of.
   *
   * Exact when the publisher also sends sound; for a camera alone it can
   * run late by about the time their upload takes. Before the first frame
   * this is `latest`.
   * `track` is the video's track id. Subscribe to `topic` first.
   */
  async atFrame(topic: string, track: string): Promise<ReadonlyMap<string, DataSample>> {
    const ms = await this.port.frameTime(track);
    return ms === undefined ? new Map(this.latest(topic)) : this.at(topic, ms);
  }

  private async startTopic(t: Topic): Promise<void> {
    t.subscribed = true;
    const media = this.port.media();
    if (media && this.topicIdOf(t.name) !== undefined) {
      try {
        t.channel = await media.subscribeData(t.name, (bytes) => this.onBytes(t.name, bytes, true));
        return;
      } catch (e) {
        console.warn(`allez: no DataChannel for ${t.name}; using the WebSocket`, e);
      }
    }
    try {
      await this.port.request("data.subscribe", { topic: t.name });
    } catch (e) {
      t.subscribed = false;
      console.warn(`allez: couldn't subscribe to ${t.name}`, e);
    }
  }

  private async stopTopic(t: Topic): Promise<void> {
    if (!t.subscribed) return;
    t.subscribed = false;
    t.channel?.close();
    t.channel = undefined;
    await this.port.request("data.unsubscribe", { topic: t.name }).catch(() => undefined);
  }

  /** @internal A join: the declared topics, the snapshot's latest samples (fresh joins), then reopen and resubscribe. */
  async onJoined(snapshot: Record<string, string> | undefined, declared: Record<string, DataTopicDecl> | undefined): Promise<void> {
    this.declared = declared ?? {};
    if (snapshot) {
      for (const t of this.topics.values()) t.latest = new Map();
      for (const [name, frame] of Object.entries(snapshot)) this.onFrame(name, frame, false);
    }
    for (const p of this.publishers.values()) {
      p.channel = undefined;
      await this.open(p).catch((e: unknown) => console.warn(`allez: couldn't reopen ${p.topic}`, e));
    }
    for (const t of this.topics.values()) {
      if (t.listeners.size === 0) continue;
      t.channel = undefined;
      await this.startTopic(t);
    }
  }

  /** @internal */
  onEvent(event: ServerEvent): void {
    if (event.type === "data.batch") this.onFrame(event.payload.topic, event.payload.frame, true);
    else if (event.type === "participant.left") {
      for (const t of this.topics.values()) {
        t.history.remove(event.payload.user_id);
        if (t.latest.delete(event.payload.user_id)) this.emit("latest", { topic: t.name, latest: t.latest });
      }
    }
  }

  private onFrame(topic: string, frame: string, live: boolean): void {
    try {
      this.onBytes(topic, fromBase64(frame), live);
    } catch (e) {
      console.warn(`allez: bad data frame on ${topic}`, e);
    }
  }

  private onBytes(topic: string, bytes: Uint8Array, live: boolean): void {
    let v: CborValue;
    try {
      v = decode(bytes);
    } catch (e) {
      return console.warn(`allez: bad data frame on ${topic}`, e);
    }
    // [version, "batch" | "agg", topic id, server ms, rows | values]
    if (!Array.isArray(v) || v.length !== 5) return;
    if (v[1] === "agg" && v[4] && typeof v[4] === "object" && !Array.isArray(v[4])) return this.onAggregates(topic, v[4] as Record<string, CborValue>);
    if (v[1] !== "batch" || !Array.isArray(v[4])) return;
    const t = this.topic(topic);
    for (const row of v[4]) {
      if (!Array.isArray(row) || row.length !== 4) continue;
      const [owner, seq, ts, payload] = row;
      if (typeof owner !== "number" || typeof seq !== "number" || typeof ts !== "number") continue;
      const from = owner === SERVER_IDX ? SERVER_SENDER : this.port.who(owner);
      if (!from) continue;
      const s: DataSample = { from, seq, ts, payload: payload ?? null };
      t.latest.set(from, s);
      t.history.add(s);
      if (live) for (const l of [...t.listeners]) l(s);
    }
    this.emit("latest", { topic, latest: t.latest });
  }

  private onAggregates(topic: string, values: Record<string, CborValue>): void {
    const out: Record<string, unknown> = {};
    for (const [key, value] of Object.entries(values)) {
      out[key] = Array.isArray(value)
        ? value.flatMap((e): RankedValue[] => {
            if (!Array.isArray(e) || typeof e[0] !== "number" || typeof e[1] !== "number") return [];
            const user = e[0] === SERVER_IDX ? SERVER_SENDER : this.port.who(e[0]);
            return user ? [{ user, value: e[1] }] : [];
          })
        : value;
    }
    this.topic(topic).aggregates = out;
    this.emit("aggregates", { topic, values: out });
  }

  /** @internal The room ended. */
  detach(): void {
    for (const t of this.topics.values()) {
      t.channel = undefined;
      t.subscribed = false;
    }
    for (const p of this.publishers.values()) p.channel = undefined;
  }
}
