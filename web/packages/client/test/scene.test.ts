import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";

import { describe, expect, it } from "vitest";

import { arrangeScene, parseScene, type Scene, type StageVideo } from "../src/scene.js";

interface Case {
  name: string;
  canvas: [number, number];
  scene: Scene;
  videos: StageVideo[];
  tiles: [string, number, number, number, number][];
}

// The fixture the server's compositor (layout.rs) and the Flutter SDK also test against.
const fixture = JSON.parse(readFileSync(fileURLToPath(new URL("../../../../protocol/fixtures/scene-layouts.json", import.meta.url)), "utf8")) as { cases: Case[] };

describe("scenes", () => {
  it("read like the server reads them", () => {
    expect(parseScene({ layout: "spotlight", focus: "ann" })).toEqual({ layout: "spotlight", focus: "ann" });
    for (const bad of [undefined, "grid", { layout: "solo" }, { layout: "scene" }]) expect(parseScene(bad)).toEqual({ layout: "grid" });
  });

  it("place every tile where the compositor draws it", () => {
    expect(fixture.cases.length).toBeGreaterThanOrEqual(40);
    for (const c of fixture.cases) {
      const [w, h] = c.canvas;
      const got = arrangeScene(parseScene(c.scene), c.videos, w > h).map(({ id, box: [x, y, bw, bh] }) => [id, Math.round(x * w), Math.round(y * h), Math.round(bw * w), Math.round(bh * h)]);
      expect(got, `${c.name} on ${w}×${h}`).toEqual(c.tiles);
    }
  });
});
