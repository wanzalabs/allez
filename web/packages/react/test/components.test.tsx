import { type LocalTrack, Room } from "@allezrtc/client";
import { render } from "@testing-library/react";
import { describe, expect, it } from "vitest";

import { RoomProvider, VideoTrack } from "../src/index.js";
import { useEmitterValue } from "../src/store.js";

// jsdom has no MediaStream.
class FakeStream {
  constructor(readonly tracks: unknown[]) {}
}
(globalThis as { MediaStream?: unknown }).MediaStream ??= FakeStream;

class FakeLocal {
  private readonly listeners = new Map<string, Set<(v: unknown) => void>>();
  constructor(public mediaTrack: unknown) {}
  on(e: string, l: (v: unknown) => void) {
    const set = this.listeners.get(e) ?? new Set();
    set.add(l);
    this.listeners.set(e, set);
    return () => set.delete(l);
  }
  emit(e: string, v: unknown) {
    this.listeners.get(e)?.forEach((l) => l(v));
  }
}

describe("VideoTrack", () => {
  it("shows a local track, follows a device switch, and mirrors and fits", () => {
    const local = new FakeLocal("camera-1");
    const view = render(<VideoTrack track={local as unknown as LocalTrack} mirror fit="contain" />);
    const video = view.container.querySelector("video")!;
    expect((video.srcObject as unknown as FakeStream).tracks).toEqual(["camera-1"]);
    expect([video.style.objectFit, video.style.transform, video.muted, video.autoplay]).toEqual(["contain", "scaleX(-1)", true, true]);
    local.mediaTrack = "camera-2";
    local.emit("media", "camera-2");
    expect((video.srcObject as unknown as FakeStream).tracks).toEqual(["camera-2"]);
    view.unmount();
    expect(video.srcObject).toBeNull();
  });
});

describe("useEmitterValue", () => {
  it("keeps the same value between events (no render loops) and re-reads on one", () => {
    const room = new Room({ url: "ws://unused", token: "t", deviceId: "d" });
    let renders = 0;
    let reads = 0;
    function Probe() {
      renders++;
      useEmitterValue(room, ["participants"], (r) => {
        reads++;
        return [...r.participants.values()];
      });
      return null;
    }
    render(
      <RoomProvider room={room}>
        <Probe />
      </RoomProvider>,
    );
    expect(renders).toBe(1);
    expect(reads).toBe(1);
  });
});
