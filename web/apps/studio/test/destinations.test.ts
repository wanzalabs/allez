import { beforeEach, describe, expect, it } from "vitest";

import { type Destination, ingestUrl, keyOf, loadDestinations, saveDestinations, setKey } from "../src/studio/destinationStore";

class Store {
  private m = new Map<string, string>();
  getItem(k: string) {
    return this.m.get(k) ?? null;
  }
  setItem(k: string, v: string) {
    this.m.set(k, v);
  }
}

beforeEach(() => {
  Object.assign(globalThis, { localStorage: new Store(), sessionStorage: new Store() });
});

const yt: Destination = { id: "d1", name: "YouTube", platform: "youtube", server: "rtmp://a.rtmp.youtube.com/live2/", enabled: true };

describe("destinations", () => {
  it("join server and key into the ingest URL; no key, no URL (except custom)", () => {
    expect(ingestUrl(yt)).toBeUndefined();
    setKey("d1", "abcd-1234");
    expect(ingestUrl(yt)).toBe("rtmp://a.rtmp.youtube.com/live2/abcd-1234");
    expect(ingestUrl({ ...yt, id: "d2", platform: "custom", server: "rtmp://cdn.example/app/key-in-url" })).toBe("rtmp://cdn.example/app/key-in-url");
  });

  it("keep stream keys out of localStorage", () => {
    saveDestinations([yt]);
    setKey("d1", "secret-key");
    expect(loadDestinations()).toEqual([yt]);
    expect(localStorage.getItem("allez-studio:destinations")).not.toContain("secret-key");
    expect(sessionStorage.getItem("allez-studio:destination-keys")).toContain("secret-key");
    expect(keyOf("d1")).toBe("secret-key");
    setKey("d1", undefined);
    expect(keyOf("d1")).toBeUndefined();
  });
});
