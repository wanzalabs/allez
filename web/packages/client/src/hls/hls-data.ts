import type { DataSample } from "../data/data.js";
import { fromBase64 } from "../data/cbor.js";

/** Samples are kept this long: players run seconds behind the live edge. */
const KEEP_MS = 120_000;

/** Options for `HlsData`. */
export interface HlsDataOptions {
  /** How often the playlist is read (default 2000 ms, a segment's length). */
  everyMs?: number;
}

/**
 * The data topics of an HLS output started with `include_data`, for people
 * who watch it with any HLS player and aren't in the room.
 *
 * ```ts
 * const data = new HlsData("https://media.example.com/hls/eg_…/index.m3u8");
 * const stop = data.start();
 * // The moment on screen, from your player.
 * data.at("hr", hls.playingDate).get("ann")?.payload;
 * ```
 */
export class HlsData {
  /** Topic → sender → samples, oldest first. */
  private readonly topics = new Map<string, Map<string, DataSample[]>>();
  private readonly seen = new Set<string>();

  constructor(
    private readonly url: string,
    private readonly options: HlsDataOptions = {},
  ) {}

  /** Read the playlist now and then; returns a function that stops. It also stops when the stream ends. */
  start(): () => void {
    let stopped = false;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const next = async () => {
      let ended = false;
      try {
        const reply = await fetch(this.url, { cache: "no-store" });
        if (reply.ok) {
          const playlist = await reply.text();
          if (stopped) return;
          this.read(playlist);
          ended = playlist.includes("#EXT-X-ENDLIST");
        }
      } catch {
        // Offline, or the server is away: the next read tries again.
      }
      if (!stopped && !ended) timer = setTimeout(() => void next(), this.options.everyMs ?? 2_000);
    };
    void next();
    return () => {
      stopped = true;
      clearTimeout(timer);
    };
  }

  /** Take the data from a playlist you already have, instead of `start`. */
  read(playlist: string): void {
    const seen = new Set<string>();
    for (const line of playlist.split("\n")) {
      if (!line.startsWith("#EXT-X-DATERANGE:") || !line.includes('CLASS="allez.data"')) continue;
      const id = /[:,]ID="([^"]*)"/.exec(line)?.[1];
      const data = /X-DATA="([^"]*)"/.exec(line)?.[1];
      if (!id || !data) continue;
      seen.add(id);
      if (this.seen.has(id)) continue;
      try {
        for (const s of JSON.parse(new TextDecoder().decode(fromBase64(data))) as Record<string, unknown>[]) this.add(s);
      } catch (e) {
        console.warn("allez: bad data in the HLS playlist", e);
      }
    }
    // Only what's still listed can come again.
    this.seen.clear();
    for (const id of seen) this.seen.add(id);
  }

  private add(s: Record<string, unknown>): void {
    const { ts, topic, user_id: from, seq, payload } = s;
    if (typeof ts !== "number" || typeof topic !== "string" || typeof from !== "string" || typeof seq !== "number") return;
    let senders = this.topics.get(topic);
    if (!senders) this.topics.set(topic, (senders = new Map()));
    let list = senders.get(from);
    if (!list) senders.set(from, (list = []));
    // Segments repeat each sender's newest sample, and late ones come out of order.
    let at = list.length;
    while (at > 0 && list[at - 1]!.ts > ts) at--;
    for (let i = at - 1; i >= 0 && list[i]!.ts === ts; i--) if (list[i]!.seq === seq) return;
    list.splice(at, 0, { from, seq, ts, payload: (payload ?? null) as DataSample["payload"] });
    // The newest old one stays: it's still current.
    const oldest = list.at(-1)!.ts - KEEP_MS;
    let drop = 0;
    while (drop + 1 < list.length && list[drop + 1]!.ts <= oldest) drop++;
    if (drop) list.splice(0, drop);
  }

  /**
   * Each sender's sample that belongs to the moment on screen: the newest
   * one taken at or before `playing`, the player's current date. Empty
   * while the player doesn't know it (null or undefined).
   */
  at(topic: string, playing: Date | number | null | undefined): ReadonlyMap<string, DataSample> {
    const out = new Map<string, DataSample>();
    if (playing === null || playing === undefined) return out;
    const ms = Number(playing);
    for (const [from, list] of this.topics.get(topic) ?? []) {
      for (let i = list.length - 1; i >= 0; i--) {
        if (list[i]!.ts > ms) continue;
        out.set(from, list[i]!);
        break;
      }
    }
    return out;
  }
}
