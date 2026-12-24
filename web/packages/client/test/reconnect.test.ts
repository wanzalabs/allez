import { afterEach, describe, expect, it } from "vitest";

import { backoff, type ConnectionState, Room, tokenExpiry } from "../src/index.js";
import { FakeServer, event, type Frame, fail, ok, until } from "./fake-server.js";

const participant = (user_id: string, idx: number) => ({ user_id, idx, name: user_id, role: "audience", media: { audio: false, video: false }, tracks: [], joined_at: 1 });
const base = { self: { user_id: "me", idx: 1, role: "cohost", caps: [] }, room: { id: "r", status: "live", policy: {} }, server_time: 1 };
const snapshot = (rev: number, ...people: string[]) => ({ rev, participants: people.map((p, i) => participant(p, i)), state: {}, tracks: [], invites: [], chat_tail: [] });
const fast = { firstWaitMs: 10, maxWaitMs: 40, graceMs: 600 };

/** A JWT with this `exp` (unsigned: only read client-side). */
const jwt = (expMs: number, n = 0) => `x.${btoa(JSON.stringify({ exp: Math.floor(expMs / 1000), n })).replace(/=+$/, "")}.sig`;

let server: FakeServer | undefined;
afterEach(async () => server?.stop());

describe("reconnecting", () => {
  it("resumes the session after a drop and replays what was missed", async () => {
    let joins = 0;
    server = await FakeServer.start((f) => {
      if (f.t === "room.leave") return [ok(f.id!)];
      if (f.t !== "room.join") return;
      joins++;
      if (joins === 1) return [ok(f.id!, { ...base, session_id: "s-1", resumed: false, snapshot: snapshot(5, "me", "ana") })];
      const missed: Frame = event("participant.joined", { participant: participant("bo", 3), rev: 9 });
      return [ok(f.id!, { ...base, session_id: "s-1", resumed: true, diff: [missed] })];
    });
    const room = new Room({ url: server.url, token: "tok", deviceId: "d-1", reconnect: fast, pingIntervalMs: 60_000 });
    const states: ConnectionState[] = [];
    const joined: boolean[] = [];
    room.on("state", (s) => states.push(s));
    room.on("joined", (r) => joined.push(r.resumed));
    const seenJoin: string[] = [];
    room.on("participant.joined", (e) => seenJoin.push(e.participant.user_id));
    await room.connect();

    server.sockets[0]!.terminate();
    await until("resumed", () => joined.length === 2);
    const resume = server.of("room.join")[1]!.d.resume;
    expect(resume).toEqual({ session_id: "s-1", rev: 5 });
    expect(joined).toEqual([false, true]);
    expect(seenJoin).toEqual(["bo"]);
    expect([...room.participants.keys()]).toEqual(["me", "ana", "bo"]);
    expect(room.revision).toBe(9);
    expect(states).toEqual(["connecting", "connected", "reconnecting", "connected"]);
    await room.leave();
  });

  it("takes a fresh snapshot when the session couldn't be resumed", async () => {
    let joins = 0;
    server = await FakeServer.start((f) => {
      if (f.t === "room.leave") return [ok(f.id!)];
      if (f.t !== "room.join") return;
      joins++;
      return [ok(f.id!, { ...base, session_id: `s-${joins}`, resumed: false, snapshot: joins === 1 ? snapshot(2, "me", "ana") : snapshot(40, "me", "zed") })];
    });
    const room = new Room({ url: server.url, token: "tok", deviceId: "d-1", reconnect: fast, pingIntervalMs: 60_000 });
    await room.connect();
    server.sockets[0]!.terminate();
    await until("rejoined", () => room.session === "s-2");
    expect([...room.participants.keys()]).toEqual(["me", "zed"]);
    expect(room.revision).toBe(40);
    await room.leave();
  });

  it("doesn't reconnect after a final close, a refusal, or once the grace runs out", async () => {
    let refuse = false;
    server = await FakeServer.start((f) => {
      if (f.t !== "room.join") return;
      if (refuse) return [fail(f.id!, "forbidden", "banned", "banned")];
      return [ok(f.id!, { ...base, session_id: "s-1", resumed: false, snapshot: snapshot(1, "me") })];
    });
    const ends: string[] = [];
    const watch = (room: Room) => room.on("disconnected", (d) => ends.push(d.reason));

    const kicked = new Room({ url: server.url, token: "tok", deviceId: "d-1", reconnect: fast, pingIntervalMs: 60_000 });
    watch(kicked);
    await kicked.connect();
    server.sockets.at(-1)!.close(4003, "kicked");
    await until("kicked", () => ends.length === 1);

    const refused = new Room({ url: server.url, token: "tok", deviceId: "d-2", reconnect: fast, pingIntervalMs: 60_000 });
    watch(refused);
    await refused.connect();
    refuse = true;
    server.sockets.at(-1)!.terminate();
    await until("refused", () => ends.length === 2);

    refuse = false;
    const lost = new Room({ url: server.url, token: "tok", deviceId: "d-3", reconnect: fast, pingIntervalMs: 60_000 });
    watch(lost);
    await lost.connect();
    await server.stop();
    server = undefined;
    await until("lost", () => ends.length === 3, 3000);
    expect(ends).toEqual(["kicked", "refused", "lost"]);
    expect(lost.state).toBe("disconnected");
  });

  it("leaving while reconnecting stops it", async () => {
    server = await FakeServer.start((f) => (f.t === "room.join" && server!.of("room.join").length === 1 ? [ok(f.id!, { ...base, session_id: "s-1", resumed: false, snapshot: snapshot(1, "me") })] : undefined));
    const room = new Room({ url: server.url, token: "tok", deviceId: "d-1", reconnect: { ...fast, firstWaitMs: 200 }, pingIntervalMs: 60_000, requestTimeoutMs: 100 });
    await room.connect();
    const ended = new Promise<{ reason: string }>((resolve) => room.on("disconnected", resolve));
    server.sockets[0]!.terminate();
    await until("reconnecting", () => room.state === "reconnecting");
    await room.leave();
    expect((await ended).reason).toBe("left");
  });
});

describe("token renewal", () => {
  it("renews before the token expires, and when the server warns", async () => {
    server = await FakeServer.start((f) => {
      if (f.t === "room.join") return [ok(f.id!, { ...base, session_id: "s-1", resumed: false, snapshot: snapshot(1, "me") })];
      if (f.t === "auth.renew") return [ok(f.id!, { expires_at: Date.now() + 3_600_000 })];
      if (f.t === "room.leave") return [ok(f.id!)];
    });
    let n = 0;
    // Expires in 60.2 s: renewal is due in 0.2 s; later tokens last an hour.
    const token = async () => (n++ === 0 ? jwt(Date.now() + 60_200, n) : jwt(Date.now() + 3_600_000, n));
    const room = new Room({ url: server.url, token, deviceId: "d-1", pingIntervalMs: 60_000 });
    await room.connect();
    await until("renewed", () => server!.of("auth.renew").length === 1, 3000);
    expect(tokenExpiry(String(server.of("auth.renew")[0]!.d.token))).toBeGreaterThan(Date.now() + 3_500_000);
    server.push(event("auth.expiring", { expires_at: Date.now() + 30_000 }));
    await until("renewed on warning", () => server!.of("auth.renew").length === 2);
    await room.leave();
  });
});

describe("helpers", () => {
  it("backs off by doubling, capped, with jitter", () => {
    expect([0, 1, 2, 3, 10].map((n) => backoff(n, {}, () => 1))).toEqual([250, 500, 1000, 2000, 8000]);
    expect(backoff(2, {}, () => 0)).toBe(500);
  });

  it("reads a JWT's expiry", () => {
    expect(tokenExpiry(jwt(1_700_000_000_000))).toBe(1_700_000_000_000);
    expect(tokenExpiry("not-a-jwt")).toBeUndefined();
  });
});
