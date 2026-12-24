import { afterEach, describe, expect, it } from "vitest";

import { Room, ServerClock, ServerError } from "../src/index.js";
import { SDK_VERSION } from "../src/version.js";
import { FakeServer, event, fail, ok, until } from "./fake-server.js";

const participant = (user_id: string, idx: number, role = "audience") => ({ user_id, idx, name: user_id, role, media: { audio: false, video: false }, tracks: [], joined_at: 1 });

function joined(re: string) {
  return ok(re, {
    session_id: "s-1",
    self: { user_id: "me", idx: 1, role: "host", caps: ["subscribe"] },
    room: { id: "r", status: "live", policy: {} },
    server_time: Date.now(),
    resumed: false,
    snapshot: { rev: 3, participants: [participant("me", 1, "host"), participant("ana", 2)], state: {}, tracks: [], invites: [], chat_tail: [] },
  });
}

let server: FakeServer | undefined;
afterEach(async () => server?.stop());

describe("Room", () => {
  it("joins as a web client and keeps track of who's here", async () => {
    server = await FakeServer.start((f) => {
      if (f.t === "room.join") return [joined(f.id!)];
      if (f.t === "ping") return [ok(f.id!, { t0: f.d.t0 as number, t1: Date.now() + 1000, t2: Date.now() + 1000 })];
      if (f.t === "room.leave") return [ok(f.id!)];
    });
    const room = new Room({ url: server.url, token: async () => "tok", deviceId: "d-1" });
    const counts: number[] = [];
    room.on("participants", (p) => counts.push(p.size));
    const result = await room.connect();

    expect(result.session_id).toBe("s-1");
    expect(server.of("room.join")[0]!.d).toEqual({ token: "tok", device_id: "d-1", client: { sdk: "web", sdk_version: SDK_VERSION, platform: "web" } });
    expect([...room.participants.keys()]).toEqual(["me", "ana"]);
    expect(room.self?.role).toBe("host");

    server.push(event("participant.joined", { participant: participant("bo", 3), rev: 4 }));
    server.push(event("role.changed", { user_id: "ana", role: "cohost", caps: [], by: "me", rev: 5 }));
    server.push(event("participant.left", { user_id: "bo", reason: "leave", rev: 6 }));
    await until("updates", () => counts.length === 4);
    expect(counts).toEqual([2, 3, 3, 2]);
    expect(room.participants.get("ana")?.role).toBe("cohost");

    await until("clock", () => room.clock.synced);
    expect(room.clock.offset).toBeGreaterThan(500);

    const ended = new Promise((resolve) => room.on("disconnected", resolve));
    await room.leave();
    expect(await ended).toMatchObject({ reason: "left" });
    expect(room.connected).toBe(false);
  });

  it("says why the room let go of you", async () => {
    server = await FakeServer.start((f) => (f.t === "room.join" ? [joined(f.id!)] : undefined));
    const room = new Room({ url: server.url, token: "tok", deviceId: "d-1", pingIntervalMs: 60_000 });
    await room.connect();
    const ended = new Promise((resolve) => room.on("disconnected", resolve));
    const reasons: string[] = [];
    room.on("room.ended", (e) => reasons.push(e.reason));
    server.push(event("room.ended", { reason: "api" }));
    server.sockets[0]!.close(4010, "room ended");
    expect(await ended).toEqual({ reason: "ended", closeCode: 4010 });
    expect(reasons).toEqual(["api"]);
  });

  it("refuses a bad join with the server's reason and leaves nothing open", async () => {
    server = await FakeServer.start((f) => (f.t === "room.join" ? [fail(f.id!, "forbidden", "banned", "banned")] : undefined));
    const room = new Room({ url: server.url, token: "tok", deviceId: "d-1" });
    const e = await room.connect().catch((err: unknown) => err);
    expect(e).toBeInstanceOf(ServerError);
    expect(e).toMatchObject({ code: "forbidden", reason: "banned" });
    expect(room.connected).toBe(false);
    await until("closed", () => server!.sockets[0]!.readyState === 3);
  });
});

describe("ServerClock", () => {
  it("takes the median offset of the last eight pings", () => {
    const clock = new ServerClock();
    expect(clock.synced).toBe(false);
    expect(Math.abs(clock.nowMs() - Date.now())).toBeLessThan(50); // local time until synced
    for (const offset of [100, 120, 5000, 110]) clock.add(0, offset, offset, 0);
    expect(clock.offset).toBe(120);
    for (let i = 0; i < 8; i++) clock.add(0, 50, 50, 0);
    expect(clock.offset).toBe(50);
  });
});
