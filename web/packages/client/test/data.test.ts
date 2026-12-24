import { Device, FakeHandler, testFakeParameters } from "mediasoup-client";
import { afterEach, describe, expect, it } from "vitest";

import { decodeCbor, encodeCbor, Room, type DataSample } from "../src/index.js";
import { fromBase64, toBase64 } from "../src/data/cbor.js";
import { event, FakeServer, type Frame, ok, until } from "./fake-server.js";

const people = [
  { user_id: "me", idx: 1, name: "Me", role: "host", media: {}, tracks: [], joined_at: 1 },
  { user_id: "rider", idx: 7, name: "Rider", role: "cohost", media: {}, tracks: [], joined_at: 1 },
];
const declared = { gps: { schema: {}, delivery: "latest", rate_in_hz: 5, fanout: "all" }, laps: { schema: {}, delivery: "event", rate_in_hz: 1, fanout: "all" } };
const batch = (topicId: number, rows: unknown[]) => toBase64(encodeCbor([0, "batch", topicId, 1000, rows]));

function server(data?: Record<string, string>): Promise<FakeServer> {
  return FakeServer.start((f) => {
    switch (f.t) {
      case "room.join":
        return [ok(f.id!, { self: { user_id: "me", idx: 1, role: "host", caps: [] }, room: { id: "r", status: "live", policy: { data_tracks: declared } }, server_time: 1, session_id: "s", resumed: false, snapshot: { rev: 1, participants: people, state: {}, tracks: [], invites: [], chat_tail: [], ...(data ? { data } : {}) } })];
      case "data.open":
        return [ok(f.id!, { track_id: "d-1", topic_id: (f.d as { topic: string }).topic === "gps" ? 0 : 1 })];
      case "data.subscribe":
        return [ok(f.id!, { topic_id: 0 })];
      case "media.capabilities":
        return [ok(f.id!, { router_rtp_capabilities: testFakeParameters.generateRouterRtpCapabilities() })];
      case "transport.create": {
        const t = testFakeParameters.generateTransportRemoteParameters();
        return [ok(f.id!, { transport_id: t.id, ice_parameters: t.iceParameters, ice_candidates: t.iceCandidates, dtls_parameters: t.dtlsParameters, sctp_parameters: t.sctpParameters, ice_servers: [] })];
      }
      default:
        return [ok(f.id!)];
    }
  });
}

let fake: FakeServer | undefined;
afterEach(async () => fake?.stop());
const ws = (url: string) => new Room({ url, token: "tok", deviceId: "d", pingIntervalMs: 60_000, dataChannels: false, autoSubscribe: false });

describe("CBOR", () => {
  it("round-trips what data frames carry, byte for byte with the Dart encoder", () => {
    const v = { lat: 53.35, n: -3, big: 2 ** 40, ok: true, none: null, tags: ["a", "b"], raw: new Uint8Array([1, 2]) };
    expect(decodeCbor(encodeCbor(v))).toEqual(v);
    // [0, 1, 500, 1.5, "hi"], as the Dart SDK encodes it.
    expect([...encodeCbor([0, 1, 500, 1.5, "hi"])]).toEqual([0x85, 0x00, 0x01, 0x19, 0x01, 0xf4, 0xfb, 0x3f, 0xf8, 0, 0, 0, 0, 0, 0, 0x62, 0x68, 0x69]);
    expect(decodeCbor(new Uint8Array([0xf9, 0x3c, 0x00]))).toBe(1); // half float
    expect(() => decodeCbor(new Uint8Array([0x82, 0x01]))).toThrow(/truncated/);
  });
});

describe("data topics over the WebSocket", () => {
  it("publishes CBOR frames with the topic id and server-clock time", async () => {
    fake = await server();
    const room = ws(fake.url);
    await room.connect();
    const gps = await room.data.publish("gps");
    expect(await room.data.publish("gps")).toBe(gps);
    await gps.send({ lat: 53.35, lon: -6.26 });
    await gps.send({ lat: 53.36, lon: -6.26 });
    expect(gps.overChannel).toBe(false);
    const frames = fake.of("data.send").map((f) => (f.d as { topic: string; samples: string[] }));
    expect(frames.map((f) => f.topic)).toEqual(["gps", "gps"]);
    const [v, topicId, seq, ts, payload] = decodeCbor(fromBase64(frames[1]!.samples[0]!)) as [number, number, number, number, unknown];
    expect([v, topicId, seq, payload]).toEqual([0, 0, 2, { lat: 53.36, lon: -6.26 }]);
    expect(Math.abs(ts - Date.now())).toBeLessThan(5_000);
    await gps.close();
    expect(fake.of("data.close")[0]!.d).toEqual({ topic: "gps" });
    await room.leave();
  });

  it("subscribes once per topic, names senders, keeps the latest and recent history", async () => {
    fake = await server({ gps: batch(0, [[7, 1, 900, { lat: 1 }]]) });
    const room = ws(fake.url);
    await room.connect();
    // The join snapshot's latest samples.
    expect(room.data.latest("gps").get("rider")?.payload).toEqual({ lat: 1 });
    const a: DataSample[] = [];
    const b: DataSample[] = [];
    const offA = room.data.subscribe("gps", (s) => a.push(s));
    const offB = room.data.subscribe("gps", (s) => b.push(s));
    await until("subscribed", () => fake!.of("data.subscribe").length === 1);
    fake.push(event("data.batch", { topic: "gps", frame: batch(0, [[7, 2, 1000, { lat: 2 }], [65535, 1, 1010, "from the API"], [99, 1, 1020, "unknown sender"]]) }));
    fake.push(event("data.batch", { topic: "gps", frame: toBase64(encodeCbor([0, "agg", 0, 1100, { total: 3, top: [[7, 12.5], [1, 3]] }])) }));
    await until("aggregates", () => room.data.aggregates("gps").total === 3);
    expect(a.map((s) => [s.from, s.seq, s.payload])).toEqual([["rider", 2, { lat: 2 }], ["server", 1, "from the API"]]);
    expect(b).toHaveLength(2);
    expect(room.data.aggregates("gps").top).toEqual([{ user: "rider", value: 12.5 }, { user: "me", value: 3 }]);
    expect(room.data.at("gps", 950).get("rider")?.seq).toBe(1);
    expect(room.data.at("gps", 1005).get("rider")?.seq).toBe(2);

    // The frame on screen decides; with no video, the latest.
    expect((await room.data.atFrame("gps", "no-such-track")).get("rider")?.seq).toBe(2);
    room.data.port.frameTime = async () => 950;
    expect((await room.data.atFrame("gps", "v-1")).get("rider")?.seq).toBe(1);

    offA();
    offB();
    await until("unsubscribed", () => fake!.of("data.unsubscribe").length === 1);
    fake.push(event("participant.left", { user_id: "rider", reason: "left", rev: 2 }));
    await until("forgotten", () => !room.data.latest("gps").has("rider"));
    await room.leave();
  });
});

describe("data topics over DataChannels", () => {
  it("opens a DataChannel for latest topics and the WebSocket for the rest", async () => {
    fake = await server();
    const room = new Room({ url: fake.url, token: "tok", deviceId: "d", pingIntervalMs: 60_000, autoSubscribe: false, mediaDevice: () => new Device({ handlerFactory: FakeHandler.createFactory(testFakeParameters) }) });
    await room.connect();
    await room.data.publish("gps");
    await room.data.publish("laps");
    const opens = fake.of("data.open").map((f) => f.d as { topic: string; transport_id?: string; sctp_stream_parameters?: Record<string, unknown> });
    expect(opens.map((o) => [o.topic, o.transport_id !== undefined])).toEqual([["gps", true], ["laps", false]]);
    expect(opens[0]!.sctp_stream_parameters).toMatchObject({ ordered: false, maxRetransmits: 0 });
    expect(opens[0]!.sctp_stream_parameters).not.toHaveProperty("maxPacketLifeTime");
    await room.leave();
  });
});

void (null as unknown as Frame);
