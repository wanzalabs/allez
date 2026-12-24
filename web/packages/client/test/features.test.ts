import { afterEach, describe, expect, it } from "vitest";

import { Room, ServerError } from "../src/index.js";
import { event, FakeServer, fail, ok, until } from "./fake-server.js";

const base = { self: { user_id: "me", idx: 1, role: "host", caps: [] }, room: { id: "r", status: "live", policy: {} }, server_time: 1, session_id: "s-1", resumed: false };
const chat = (id: string, text: string) => ({ message_id: id, from: "guest", text, ts: 1 });
const snapshot = {
  rev: 5,
  participants: [],
  state: { agenda: { value: { step: 1 }, rev: 3, by: "me" } },
  tracks: [],
  invites: [{ invite_id: "i-1", kind: "cohost_request", from: "guest", status: "pending", created_at: 1, expires_at: 2 }],
  chat_tail: [chat("m-1", "hi"), chat("m-2", "hello")],
  counts: { viewers: 12, cohosts: 1 },
};

let server: FakeServer | undefined;
afterEach(async () => server?.stop());

const room = (url: string) => new Room({ url, token: "tok", deviceId: "d", pingIntervalMs: 60_000, reconnect: { firstWaitMs: 10, maxWaitMs: 20, graceMs: 2000 } });

describe("room features", () => {
  it("keeps chat, shared state, invites, speakers and counts from the snapshot and events", async () => {
    server = await FakeServer.start((f) => (f.t === "room.join" ? [ok(f.id!, { ...base, snapshot })] : f.t === "room.leave" ? [ok(f.id!)] : undefined));
    const r = room(server.url);
    const closed: unknown[] = [];
    r.on("inviteClosed", (c) => closed.push(c));
    await r.connect();
    expect(r.chat.messages.map((m) => m.text)).toEqual(["hi", "hello"]);
    expect(r.sharedState.get("agenda")).toEqual({ value: { step: 1 }, rev: 3, by: "me" });
    expect([...r.cohost.invites.keys()]).toEqual(["i-1"]);
    expect(r.counts).toEqual({ viewers: 12, cohosts: 1 });

    server.push(event("chat.message", { ...chat("m-3", "new"), rev: 6 }));
    server.push(event("chat.message", { ...chat("m-3", "new"), rev: 6 }));
    server.push(event("chat.deleted", { message_id: "m-1", by: "me", rev: 7 }));
    server.push(event("state.changed", { key: "agenda", value: { step: 2 }, rev: 4, room_rev: 8, by: "guest" }));
    server.push(event("state.changed", { key: "old", value: null, rev: 1, room_rev: 9, by: "guest" }));
    server.push(event("invite.updated", { invite_id: "i-1", status: "timeout", by: "server", rev: 10 }));
    server.push(event("room.speakers", { dominant: "guest", speaking: ["guest", "me"] }));
    server.push(event("room.counts", { viewers: 40, cohosts: 2 }));
    await until("all applied", () => r.counts?.viewers === 40);
    expect(r.chat.messages.map((m) => m.message_id)).toEqual(["m-2", "m-3"]);
    expect(r.sharedState.get("agenda")?.value).toEqual({ step: 2 });
    expect(r.cohost.invites.size).toBe(0);
    expect(closed).toEqual([{ inviteId: "i-1", status: "timeout" }]);
    expect([r.speakers.dominant, [...r.speakers.speaking]]).toEqual(["guest", ["guest", "me"]]);
    // The room revision follows room_rev, not the key's.
    expect(r.revision).toBe(10);
    await r.leave();
  });

  it("retries a conflicting update after the newer value arrives", async () => {
    let sets = 0;
    server = await FakeServer.start((f) => {
      if (f.t === "room.join") return [ok(f.id!, { ...base, snapshot })];
      if (f.t === "state.set") {
        sets++;
        if (sets === 1) return [fail(f.id!, "conflict", "changed"), event("state.changed", { key: "agenda", value: { step: 7 }, rev: 4, room_rev: 6, by: "guest" })];
        return [ok(f.id!, { rev: 5 })];
      }
      return f.t === "room.leave" ? [ok(f.id!)] : undefined;
    });
    const r = room(server.url);
    await r.connect();
    const rev = await r.sharedState.update("agenda", (old) => ({ step: ((old as { step: number }).step ?? 0) + 1 }));
    expect(rev).toBe(5);
    expect(server.of("state.set").map((f) => f.d)).toEqual([
      { key: "agenda", value: { step: 2 }, if_rev: 3 },
      { key: "agenda", value: { step: 8 }, if_rev: 4 },
    ]);
    await r.leave();
  });

  it("sends chat once even when the connection drops mid-send", async () => {
    let sends = 0;
    server = await FakeServer.start((f, socket) => {
      if (f.t === "room.join") return [ok(f.id!, sends ? { ...base, resumed: true, diff: [] } : { ...base, snapshot })];
      if (f.t === "chat.send") {
        // The first reply is lost with the connection.
        if (++sends === 1) {
          socket.terminate();
          return undefined;
        }
        return [ok(f.id!, { message_id: "m-9", ts: 2 })];
      }
      return f.t === "room.leave" ? [ok(f.id!)] : undefined;
    });
    const r = room(server.url);
    await r.connect();
    expect(await r.chat.send("are you there?", { mentions: ["guest"] })).toBe("m-9");
    const [first, second] = server.of("chat.send").map((f) => f.d as { client_msg_id: string; text: string; mentions: string[] });
    expect(second!.client_msg_id).toBe(first!.client_msg_id);
    expect([second!.text, second!.mentions]).toEqual(["are you there?", ["guest"]]);
    await r.leave();
  });

  it("moderates and co-hosts through the server, which says no without the capability", async () => {
    server = await FakeServer.start((f) => {
      switch (f.t) {
        case "room.join":
          return [ok(f.id!, { ...base, snapshot })];
        case "invite.create":
          return [ok(f.id!, { invite: { invite_id: "i-2", kind: "cohost_invite", from: "me", to: "guest", status: "pending", created_at: 1, expires_at: 2 } })];
        case "invite.respond":
          return [ok(f.id!, { invite: { invite_id: "i-1", kind: "cohost_request", from: "guest", status: "accepted", created_at: 1, expires_at: 2 } })];
        case "room.end":
          return [fail(f.id!, "forbidden", "needs room:end")];
        default:
          return [ok(f.id!)];
      }
    });
    const r = room(server.url);
    await r.connect();
    expect(await r.cohost.invite("guest", "join me")).toBe("i-2");
    expect(await r.cohost.accept("i-1")).toBe("accepted");
    await r.moderation.setRole("guest", "audience");
    await r.moderation.kick("troll", { reason: "spam", banMs: 60_000 });
    await r.moderation.mute("guest", "audio");
    await r.moderation.muteAll("video");
    await r.moderation.askUnmute("audio");
    await r.moderation.askUnmute("audio", "guest");
    await r.updateSelf({ name: "Me" });
    await r.cohost.stepDown();
    await expect(r.moderation.endRoom()).rejects.toBeInstanceOf(ServerError);
    expect(server.received.filter((f) => !["room.join", "ping"].includes(f.t)).map((f) => [f.t, f.d])).toEqual([
      ["invite.create", { kind: "cohost_invite", to: "guest", message: "join me" }],
      ["invite.respond", { invite_id: "i-1", accept: true }],
      ["role.set", { user_id: "guest", role: "audience" }],
      ["participant.kick", { user_id: "troll", reason: "spam", ban_ms: 60_000 }],
      ["media.mute", { user_id: "guest", kind: "audio", allow_unmute: false }],
      ["media.mute_all", { kind: "video", roles: ["cohost", "audience"], allow_unmute: false }],
      ["media.ask_unmute", { kind: "audio" }],
      ["media.ask_unmute", { kind: "audio", user_id: "guest" }],
      ["participant.update", { name: "Me" }],
      ["role.set", { user_id: "me", role: "audience" }],
      ["room.end", {}],
    ]);
    await r.leave();
  });
});
