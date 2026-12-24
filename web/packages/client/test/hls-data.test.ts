import { afterEach, describe, expect, it, vi } from "vitest";

import { HlsData } from "../src/index.js";

const b64 = (v: unknown) => Buffer.from(JSON.stringify(v)).toString("base64");
const s = (ts: number, user_id: string, seq: number, payload: unknown, topic = "hr") => ({ ts, topic, user_id, seq, payload });
const tag = (id: string, samples: unknown[]) => `#EXT-X-DATERANGE:ID="${id}",CLASS="allez.data",START-DATE="2026-12-22T18:53:00.000Z",DURATION=2.000,X-DATA="${b64(samples)}"`;
const playlist = (...tags: string[]) => ["#EXTM3U", ...tags.flatMap((t) => ["#EXTINF:2.0,", t, "seg.ts"]), ""].join("\n");

afterEach(() => vi.unstubAllGlobals());

describe("data in an HLS playlist", () => {
  it("gives what was current at the moment on screen", () => {
    const d = new HlsData("x");
    d.read(playlist(tag("data-1", [s(1000, "ann", 1, 70), s(2000, "ann", 2, 71), s(1500, "bén", 1, "☀")]), '#EXT-X-DATERANGE:ID="ad",CLASS="other",X-DATA="!!"'));
    expect(d.at("hr", 999).size).toBe(0);
    expect(d.at("hr", 1999).get("ann")?.payload).toBe(70);
    expect(d.at("hr", new Date(2000)).get("ann")).toEqual({ from: "ann", seq: 2, ts: 2000, payload: 71 });
    expect(d.at("hr", 5000).get("bén")?.payload).toBe("☀");
    expect(d.at("hr", null).size + d.at("score", 5000).size).toBe(0);
  });

  it("takes repeats once and late samples in order, and keeps a slow topic's last one", () => {
    const d = new HlsData("x");
    d.read(playlist(tag("data-1", [s(1000, "ann", 1, 1), s(3000, "ann", 3, 3), s(900, "ann", 1, "goal", "score")])));
    d.read(playlist(tag("data-1", []), tag("data-2", [s(3000, "ann", 3, 3), s(2000, "ann", 2, 2)])));
    expect([1500, 2500, 3500].map((t) => d.at("hr", t).get("ann")?.payload)).toEqual([1, 2, 3]);
    d.read(playlist(tag("data-3", [s(500_000, "ann", 4, 4)])));
    expect(d.at("hr", 400_000).get("ann")?.payload).toBe(3);
    expect(d.at("hr", 1500).size).toBe(0);
    expect(d.at("score", 500_000).get("ann")?.payload).toBe("goal");
  });

  it("reads until the stream ends, through a failure", async () => {
    const replies = [playlist(tag("data-1", [s(1, "ann", 1, 1)])), undefined, `${playlist(tag("data-2", [s(2, "ann", 2, 2)]))}#EXT-X-ENDLIST\n`];
    let calls = 0;
    vi.stubGlobal("fetch", async () => {
      const text = replies[calls++];
      if (text === undefined) throw new TypeError("offline");
      return new Response(text);
    });
    const d = new HlsData("x", { everyMs: 1 });
    const stop = d.start();
    await vi.waitFor(() => expect(d.at("hr", 5).get("ann")?.payload).toBe(2));
    await new Promise((r) => setTimeout(r, 30));
    expect(calls).toBe(3);
    stop();
  });
});
