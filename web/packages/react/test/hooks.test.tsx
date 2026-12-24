import { Room } from "@allezrtc/client";
import { act, cleanup, render, screen, waitFor } from "@testing-library/react";
import { StrictMode } from "react";
import { afterEach, describe, expect, it } from "vitest";
import WebSocket from "ws";

import { RoomProvider, useChat, useConnect, useDataAtFrame, useConnectionState, useParticipants, useSharedState, useSpeakers } from "../src/index.js";
import { event, FakeServer, ok } from "../../client/test/fake-server.js";

const join = (f: { id?: string }) =>
  ok(f.id!, {
    self: { user_id: "me", idx: 1, role: "host", caps: [] },
    room: { id: "r", status: "live", policy: {} },
    server_time: 1,
    session_id: "s",
    resumed: false,
    snapshot: {
      rev: 1,
      participants: [{ user_id: "me", idx: 1, name: "Me", role: "host", media: {}, tracks: [], joined_at: 1 }],
      state: { title: { value: "Morning run", rev: 1, by: "me" } },
      tracks: [],
      invites: [],
      chat_tail: [{ message_id: "m-1", from: "me", text: "hi", ts: 1 }],
    },
  });

let server: FakeServer | undefined;
afterEach(async () => {
  cleanup();
  await server?.stop();
});

function Panel() {
  const state = useConnectionState();
  const people = useParticipants();
  const { messages } = useChat();
  const { entry } = useSharedState("title");
  const speakers = useSpeakers();
  return (
    <div>
      <p data-testid="state">{state}</p>
      <p data-testid="people">{people.map((p) => p.name).join(",")}</p>
      <p data-testid="chat">{messages.map((m) => m.text).join("|")}</p>
      <p data-testid="title">{String(entry?.value ?? "")}</p>
      <p data-testid="speaking">{[...speakers.speaking].join(",")}</p>
    </div>
  );
}

const text = (id: string) => screen.getByTestId(id).textContent;

describe("hooks", () => {
  it("follow the room as events arrive", async () => {
    server = await FakeServer.start((f) => (f.t === "room.join" ? [join(f)] : [ok(f.id!)]));
    const room = new Room({ url: server.url, token: "t", deviceId: "d", pingIntervalMs: 60_000, WebSocket: WebSocket as never });
    render(
      <RoomProvider room={room}>
        <Panel />
      </RoomProvider>,
    );
    expect(text("state")).toBe("idle");
    await act(() => room.connect());
    expect([text("state"), text("people"), text("chat"), text("title")]).toEqual(["connected", "Me", "hi", "Morning run"]);

    act(() => {
      server!.push(event("participant.joined", { participant: { user_id: "ann", idx: 2, name: "Ann", role: "audience", media: {}, tracks: [], joined_at: 2 }, rev: 2 }));
      server!.push(event("chat.message", { message_id: "m-2", from: "ann", text: "hello", ts: 2, rev: 3 }));
      server!.push(event("state.changed", { key: "title", value: "Evening run", rev: 2, room_rev: 4, by: "me" }));
      server!.push(event("room.speakers", { dominant: "ann", speaking: ["ann"] }));
    });
    await waitFor(() => expect(text("speaking")).toBe("ann"));
    expect([text("people"), text("chat"), text("title")]).toEqual(["Me,Ann", "hi|hello", "Evening run"]);
    await act(() => room.leave());
    await waitFor(() => expect(text("state")).toBe("disconnected"));
  });
});

describe("useConnect", () => {
  it("joins while mounted, survives StrictMode's double mount, and leaves on unmount", async () => {
    server = await FakeServer.start((f) => (f.t === "room.join" ? [join(f)] : [ok(f.id!)]));
    const url = server.url;
    function App() {
      const { room, error } = useConnect({ url, token: "t", deviceId: "d", pingIntervalMs: 60_000, WebSocket: WebSocket as never });
      if (error) return <p>{error.message}</p>;
      return room ? (
        <RoomProvider room={room}>
          <Panel />
        </RoomProvider>
      ) : null;
    }
    const view = render(
      <StrictMode>
        <App />
      </StrictMode>,
    );
    await waitFor(() => expect(text("state")).toBe("connected"));
    // StrictMode mounted twice: the first room left once it had joined.
    await waitFor(() => expect(server!.of("room.leave")).toHaveLength(1));
    expect(server.of("room.join")).toHaveLength(2);
    view.unmount();
    await waitFor(() => expect(server!.of("room.leave")).toHaveLength(2));
  });

  it("useDataAtFrame follows the frame on screen", async () => {
    server = await FakeServer.start((f) => (f.t === "room.join" ? [join(f)] : [ok(f.id!)]));
    const room = new Room({ url: server.url, token: "t", deviceId: "d", pingIntervalMs: 60_000, WebSocket: WebSocket as never });
    const sample = (seq: number) => new Map([["rider", { from: "rider", seq, ts: seq, payload: seq * 10 }]]);
    let now = sample(1);
    const asked: string[][] = [];
    room.data.atFrame = async (...a) => (asked.push(a), now);
    function Bpm({ track }: { track?: string }) {
      return <p data-testid="bpm">{String(useDataAtFrame("hr", track, 10).get("rider")?.payload ?? "none")}</p>;
    }
    const at = (track?: string) => (
      <RoomProvider room={room}>
        <Bpm {...(track ? { track } : {})} />
      </RoomProvider>
    );
    const view = render(at());
    expect(text("bpm")).toBe("none");
    expect(asked).toEqual([]);
    view.rerender(at("v-1"));
    await waitFor(() => expect(text("bpm")).toBe("10"));
    now = sample(2);
    await waitFor(() => expect(text("bpm")).toBe("20"));
    expect(asked[0]).toEqual(["hr", "v-1"]);
    view.rerender(at());
    await waitFor(() => expect(text("bpm")).toBe("none"));
  });
});
