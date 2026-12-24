import { FakeMediaStreamTrack } from "fake-mediastreamtrack";
import { Device, FakeHandler, testFakeParameters } from "mediasoup-client";
import { afterEach, describe, expect, it } from "vitest";

import { Room } from "../src/index.js";
import { FakeServer, type Frame, ok, until } from "./fake-server.js";

const base = { self: { user_id: "me", idx: 1, role: "host", caps: [] }, room: { id: "r", status: "live", policy: {} }, server_time: 1 };
const snapshot = { rev: 1, participants: [], state: {}, tracks: [], invites: [], chat_tail: [] };
const fakeDevice = () => new Device({ handlerFactory: FakeHandler.createFactory(testFakeParameters) });

function mediaServer(): Promise<FakeServer> {
  let produced = 0;
  let joins = 0;
  return FakeServer.start((f) => {
    switch (f.t) {
      case "room.join":
        joins++;
        return [ok(f.id!, { ...base, session_id: "s-1", resumed: joins > 1, ...(joins > 1 ? { diff: [] } : { snapshot }) })];
      case "media.capabilities":
        return [ok(f.id!, { router_rtp_capabilities: testFakeParameters.generateRouterRtpCapabilities() })];
      case "transport.create": {
        const t = testFakeParameters.generateTransportRemoteParameters();
        return [ok(f.id!, { transport_id: t.id, ice_parameters: t.iceParameters, ice_candidates: t.iceCandidates, dtls_parameters: t.dtlsParameters, sctp_parameters: t.sctpParameters, ice_servers: [{ urls: ["turn:turn.example:3478"], username: "u", credential: "c" }] })];
      }
      case "media.produce":
        return [ok(f.id!, { track_id: `t-${++produced}` })];
      case "media.device":
      case "transport.connect":
      case "media.pause":
      case "media.resume":
      case "media.set_orientation":
      case "media.unpublish":
      case "room.leave":
        return [ok(f.id!)];
      default:
        return undefined;
    }
  });
}

const camera = (width = 720, height = 1280) => new FakeMediaStreamTrack({ kind: "video", settings: { width, height } }) as unknown as MediaStreamTrack;
const mic = () => new FakeMediaStreamTrack({ kind: "audio" }) as unknown as MediaStreamTrack;

let server: FakeServer | undefined;
afterEach(async () => server?.stop());

describe("publishing", () => {
  it("sends a portrait camera with three simulcast layers, and a microphone", async () => {
    server = await mediaServer();
    const room = new Room({ url: server.url, token: "tok", deviceId: "d", pingIntervalMs: 60_000, mediaDevice: fakeDevice });
    await room.connect();
    const cam = await room.publish(camera());
    const voice = await room.publish(mic(), { muted: true });

    expect(server.received.map((f) => f.t).filter((t) => t !== "ping")).toEqual(["room.join", "media.capabilities", "media.device", "transport.create", "transport.connect", "media.produce", "media.produce"]);
    expect(server.of("transport.create")[0]!.d).toEqual({ direction: "send", sctp: true });
    const [video, audio] = server.of("media.produce").map((f) => f.d);
    expect(video).toMatchObject({ kind: "video", source: "camera", orientation: "portrait", layers: [{ id: "r0", width: 180, height: 320 }, { id: "r1", width: 360, height: 640 }, { id: "r2", width: 720, height: 1280 }] });
    // Three encodings (the fake handler drops their rids; Chrome's keeps r0..r2).
    expect((video!.rtp_parameters as { encodings: unknown[] }).encodings).toHaveLength(3);
    expect(audio).toMatchObject({ kind: "audio", source: "microphone", paused: true });
    expect(audio!.layers).toBeUndefined();
    expect([cam.trackId, voice.trackId, voice.muted]).toEqual(["t-1", "t-2", true]);
    expect(room.localTracks).toEqual([cam, voice]);
    await room.leave();
  });

  it("mutes, rotates and stops; the server can stop a track too", async () => {
    server = await mediaServer();
    const room = new Room({ url: server.url, token: "tok", deviceId: "d", pingIntervalMs: 60_000, mediaDevice: fakeDevice });
    await room.connect();
    const cam = await room.publish(camera(1280, 720));
    const voice = await room.publish(mic());
    const mutes: boolean[] = [];
    cam.on("muted", (m) => mutes.push(m));
    await cam.mute();
    await cam.unmute();
    await cam.setOrientation("portrait");
    expect(mutes).toEqual([true, false]);
    expect(server.of("media.pause")[0]!.d).toEqual({ track_id: "t-1" });
    expect(server.of("media.resume")[0]!.d).toEqual({ track_id: "t-1" });
    expect(server.of("media.set_orientation")[0]!.d).toEqual({ track_id: "t-1", orientation: "portrait" });

    await cam.stop();
    expect(server.of("media.unpublish")[0]!.d).toEqual({ track_id: "t-1" });
    expect(cam.published).toBe(false);

    const command: Frame = { v: 0, t: "media.stop", id: "s-9", ts: Date.now(), d: { track_ids: ["t-2"], reason: "demoted" } };
    server.push(command);
    await until("stopped by the server", () => !voice.published);
    await until("answered", () => server!.received.some((f) => f.t === "ok" && f.re === "s-9"));
    expect(room.localTracks).toEqual([]);
    await room.leave();
  });

  it("publishes again after a reconnect, keeping the same track objects", async () => {
    server = await mediaServer();
    const room = new Room({ url: server.url, token: "tok", deviceId: "d", pingIntervalMs: 60_000, mediaDevice: fakeDevice, reconnect: { firstWaitMs: 10, maxWaitMs: 20, graceMs: 2000 } });
    await room.connect();
    const cam = await room.publish(camera());
    const ids: string[] = [];
    cam.on("published", (id) => ids.push(id));
    server.sockets[0]!.terminate();
    await until("republished", () => ids.length === 1);
    expect(ids).toEqual(["t-2"]);
    expect(cam.trackId).toBe("t-2");
    expect(server.of("media.produce")).toHaveLength(2);
    expect(server.of("transport.create")).toHaveLength(2);
    await room.leave();
  });
});
