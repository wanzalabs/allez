import { afterEach, describe, expect, it } from "vitest";

import { ConnectionClosedError, RequestTimeoutError, ServerError, SignalClient } from "../src/index.js";
import { FakeServer, event, fail, ok, until } from "./fake-server.js";

let server: FakeServer | undefined;
afterEach(async () => server?.stop());

describe("SignalClient", () => {
  it("matches replies to requests by id, and turns errors into ServerError", async () => {
    server = await FakeServer.start((f) => {
      if (f.t === "ping") return [ok(f.id!, { t0: f.d.t0 as number, t1: 1, t2: 2 })];
      if (f.t === "room.end") return [fail(f.id!, "forbidden", "you can't end this room", "not_host")];
    });
    const signal = await SignalClient.connect(server.url);
    const pong = await signal.request("ping", { t0: 5 });
    expect(pong).toEqual({ t0: 5, t1: 1, t2: 2 });
    const refused = await signal.request("room.end", {}).catch((e: unknown) => e);
    expect(refused).toBeInstanceOf(ServerError);
    expect(refused).toMatchObject({ code: "forbidden", reason: "not_host", message: "you can't end this room" });
    const sent = server.of("ping")[0]!;
    expect(sent).toMatchObject({ v: 0, t: "ping", id: "c-1", d: { t0: 5 } });
    expect(typeof sent.ts).toBe("number");
    signal.close();
  });

  it("times out, ignores unknown events, and fails pending requests on close", async () => {
    server = await FakeServer.start(() => undefined);
    const signal = await SignalClient.connect(server.url, { requestTimeoutMs: 50 });
    await expect(signal.request("ping", { t0: 1 })).rejects.toBeInstanceOf(RequestTimeoutError);

    const seen: string[] = [];
    signal.onEvent((e) => seen.push(e.type));
    server.push(event("something.new", {}));
    server.push(event("room.counts", { viewers: 3, cohosts: 1 }));
    await until("an event", () => seen.length === 1);
    expect(seen).toEqual(["room.counts"]);

    // Its own connection: 50 ms can pass before the close arrives.
    const patient = await SignalClient.connect(server.url);
    const pending = patient.request("room.leave", {});
    server.sockets[1]!.close(4010, "room ended");
    await expect(pending).rejects.toBeInstanceOf(ConnectionClosedError);
    expect(await patient.whenClosed()).toBe(4010);
    await expect(patient.request("ping", { t0: 1 })).rejects.toBeInstanceOf(ConnectionClosedError);
  });

  it("rejects when nothing listens", async () => {
    await expect(SignalClient.connect("ws://127.0.0.1:1")).rejects.toBeInstanceOf(ConnectionClosedError);
  });
});
