import { Device, FakeHandler, testFakeParameters } from "mediasoup-client";
import { afterEach, describe, expect, it } from "vitest";

import { type RemoteTrack, Room } from "../src/index.js";
import { event, FakeServer, type Frame, ok, until } from "./fake-server.js";

// Node has no MediaStream.
globalThis.MediaStream ??= class {
  constructor(private readonly list: MediaStreamTrack[]) {}
  getTracks() {
    return this.list;
  }
} as unknown as typeof MediaStream;

const fakeDevice = () => new Device({ handlerFactory: FakeHandler.createFactory(testFakeParameters) });
const track = (id: string, owner: string, kind: string, source: string) => ({ track_id: id, owner, kind, source, paused: false });
const tracks = [track("v-host", "host", "video", "camera"), track("a-host", "host", "audio", "microphone"), track("d-host", "host", "data", "data"), track("v-me", "me", "video", "camera")];

function server(): Promise<FakeServer> {
  let joins = 0;
  let consumers = 0;
  return FakeServer.start((f) => {
    switch (f.t) {
      case "room.join": {
        joins++;
        const base = { self: { user_id: "me", idx: 1, role: "host", caps: [] }, room: { id: "r", status: "live", policy: {} }, server_time: 1, session_id: "s-1" };
        // A reconnect resumes with nothing missed.
        return [ok(f.id!, joins > 1 ? { ...base, resumed: true, diff: [] } : { ...base, resumed: false, snapshot: { rev: 1, participants: [], state: {}, tracks, invites: [], chat_tail: [] } })];
      }
      case "media.capabilities":
        return [ok(f.id!, { router_rtp_capabilities: testFakeParameters.generateRouterRtpCapabilities() })];
      case "transport.create": {
        const t = testFakeParameters.generateTransportRemoteParameters();
        return [ok(f.id!, { transport_id: t.id, ice_parameters: t.iceParameters, ice_candidates: t.iceCandidates, dtls_parameters: t.dtlsParameters, ice_servers: [] })];
      }
      case "media.subscribe": {
        const trackId = (f.d as { track_id: string }).track_id;
        const audio = trackId.startsWith("a-");
        const c = testFakeParameters.generateConsumerRemoteParameters({ codecMimeType: audio ? "audio/opus" : "video/VP8" });
        return [ok(f.id!, { consumer_id: `c-${++consumers}`, track_id: trackId, kind: audio ? "audio" : "video", rtp_parameters: c.rtpParameters, paused: false })];
      }
      case "media.device":
      case "transport.connect":
      case "media.consumer_resume":
      case "media.unsubscribe":
      case "media.set_visibility":
      case "media.set_preference":
      case "room.leave":
        return [ok(f.id!)];
      default:
        return undefined;
    }
  });
}

const subscribed = (s: FakeServer) => s.of("media.subscribe").map((f) => (f.d as { track_id: string }).track_id);

let fake: FakeServer | undefined;
afterEach(async () => fake?.stop());

describe("subscribing", () => {
  it("receives everyone else's audio and video, and follows the track list", async () => {
    fake = await server();
    const room = new Room({ url: fake.url, token: "tok", deviceId: "d", pingIntervalMs: 60_000, mediaDevice: fakeDevice });
    const got: RemoteTrack[] = [];
    room.on("track", (t) => got.push(t));
    await room.connect();
    await until("both subscribed", () => got.length === 2);
    // Not your own, not data; each resumed once it exists.
    expect(subscribed(fake).sort()).toEqual(["a-host", "v-host"]);
    expect(fake.of("media.consumer_resume")).toHaveLength(2);
    expect(fake.of("transport.create").map((f) => f.d)).toEqual([{ direction: "recv", sctp: true }]);
    const video = got.find((t) => t.kind === "video")!;
    expect([video.owner, video.source, video.mediaTrack?.kind, video.stream?.getTracks().length]).toEqual(["host", "camera", "video", 1]);
    expect(room.tracks.size).toBe(4);

    const layers: (string | null)[] = [];
    video.on("layer", (l) => layers.push(l));
    fake.push(event("subscription.layer", { consumer_id: video.consumerId, layer: "r1", reason: "bandwidth" }));
    fake.push(event("track.updated", { track_id: "v-host", paused: true, orientation: "portrait", rev: 2 }));
    fake.push(event("track.published", { track: track("v-guest", "guest", "video", "camera"), rev: 3 }));
    await until("the guest", () => got.length === 3);
    expect(layers).toEqual(["r1"]);
    expect([video.paused, video.orientation]).toEqual([true, "portrait"]);

    fake.push(event("track.unpublished", { track_id: "v-host", reason: "unpublished", rev: 4 }));
    await until("ended", () => video.ended);
    expect(room.remoteTracks.map((t) => t.trackId).sort()).toEqual(["a-host", "v-guest"]);
    expect(room.tracks.has("v-host")).toBe(false);
    await room.leave();
  });

  it("reports visibility and caps, and keeps both across a reconnect", async () => {
    fake = await server();
    const room = new Room({ url: fake.url, token: "tok", deviceId: "d", pingIntervalMs: 60_000, mediaDevice: fakeDevice, reconnect: { firstWaitMs: 10, maxWaitMs: 20, graceMs: 2000 } });
    await room.connect();
    await until("subscribed", () => room.remoteTracks.length === 2 && room.remoteTracks.every((t) => t.mediaTrack));
    const video = room.remoteTracks.find((t) => t.kind === "video")!;
    const first = video.consumerId;
    await video.setVisible(true, { w: 640, h: 360 });
    await video.setMaxLayer("r1");
    await video.setPriority("high");
    expect(fake.of("media.set_visibility").map((f) => f.d)).toEqual([{ consumer_id: first, visible: true, size: { w: 640, h: 360 } }]);
    expect(fake.of("media.set_preference").map((f) => f.d).at(-1)).toEqual({ consumer_id: first, max_layer: "r1", priority: "high" });

    const media: MediaStreamTrack[] = [];
    video.on("media", (m) => media.push(m));
    fake.sockets[0]!.terminate();
    await until("resubscribed", () => media.length === 1 && fake!.of("media.set_visibility").length === 2);
    // The same object, a new consumer, the settings sent again.
    expect(room.remoteTracks).toContain(video);
    expect(video.consumerId).not.toBe(first);
    expect(fake.of("media.set_preference").map((f) => f.d).at(-1)).toEqual({ consumer_id: video.consumerId, max_layer: "r1", priority: "high" });
    expect(fake.of("media.set_visibility").map((f) => f.d).at(-1)).toEqual({ consumer_id: video.consumerId, visible: true, size: { w: 640, h: 360 } });
    await room.leave();
  });

  it("with autoSubscribe off, subscribes only when asked", async () => {
    fake = await server();
    const room = new Room({ url: fake.url, token: "tok", deviceId: "d", pingIntervalMs: 60_000, mediaDevice: fakeDevice, autoSubscribe: false });
    await room.connect();
    await new Promise((r) => setTimeout(r, 50));
    expect(subscribed(fake)).toEqual([]);
    const audio = await room.subscribe("a-host");
    expect(await room.subscribe("a-host")).toBe(audio);
    await expect(room.subscribe("d-host")).rejects.toThrow(/data/);
    await audio.unsubscribe();
    expect(audio.ended).toBe(true);
    expect((fake.of("media.unsubscribe")[0] as Frame).d).toEqual({ consumer_id: "c-1" });
    await room.leave();
  });
});
