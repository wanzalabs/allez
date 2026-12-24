import { Room } from "@allezrtc/client";
import { act, cleanup, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import WebSocket from "ws";

import { RoomProvider, SceneStage, useScene } from "../src/index.js";
import { event, FakeServer, ok } from "../../client/test/fake-server.js";

const join = (f: { id?: string }) =>
  ok(f.id!, {
    self: { user_id: "me", idx: 1, role: "audience", caps: [] },
    room: { id: "r", status: "live", policy: {} },
    server_time: 1,
    session_id: "s",
    resumed: false,
    snapshot: { rev: 1, participants: [], state: { scene: { value: { layout: "spotlight", focus: "ann" }, rev: 1, by: "host" } }, tracks: [], invites: [], chat_tail: [] },
  });

let server: FakeServer | undefined;
afterEach(async () => {
  cleanup();
  await server?.stop();
});

function Layout() {
  const { scene } = useScene();
  return <p data-testid="scene">{`${scene.layout}:${scene.focus ?? ""}`}</p>;
}

describe("scenes", () => {
  it("follow the host's scene, and a bad value is a grid", async () => {
    server = await FakeServer.start((f) => (f.t === "room.join" ? [join(f)] : [ok(f.id!)]));
    const room = new Room({ url: server.url, token: "t", deviceId: "d", pingIntervalMs: 60_000, WebSocket: WebSocket as never });
    render(
      <RoomProvider room={room}>
        <Layout />
        <SceneStage orientation="landscape" className="stage" />
      </RoomProvider>,
    );
    await act(() => room.connect());
    await waitFor(() => expect(screen.getByTestId("scene").textContent).toBe("spotlight:ann"));
    act(() => server!.push(event("state.changed", { key: "scene", value: { layout: "screen" }, rev: 2, room_rev: 2, by: "host" })));
    await waitFor(() => expect(screen.getByTestId("scene").textContent).toBe("screen:"));
    act(() => server!.push(event("state.changed", { key: "scene", value: "nonsense", rev: 3, room_rev: 3, by: "host" })));
    await waitFor(() => expect(screen.getByTestId("scene").textContent).toBe("grid:"));
    // The stage keeps the live's shape, empty while nobody is on camera.
    const stage = document.querySelector(".stage") as HTMLElement;
    expect(stage.style.aspectRatio).toBe("16 / 9");
    expect(stage.childElementCount).toBe(0);
  });
});
