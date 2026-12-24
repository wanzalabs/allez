/**
 * Scenes: the room's `scene` state key, which a host sets,
 * and where each video goes, by the same arithmetic as the server's
 * compositor (`server/crates/engine/src/layout.rs`). So a viewer's stage,
 * the Studio's and the recordings and restreams all show the same picture.
 * Checked against `protocol/fixtures/scene-layouts.json`, as the server
 * and the Flutter SDK are.
 */
/** `screen` is shown as "Presentation": the screen share big, cameras beside it. */
export type SceneLayout = "grid" | "spotlight" | "screen";

export interface Scene {
  layout: SceneLayout;
  /** Spotlight: the user id in the main tile (none: the first host). */
  focus?: string;
}

export const SCENE_KEY = "scene";
export const DEFAULT_SCENE: Scene = { layout: "grid" };

/** A state value as a scene; anything invalid is the grid (as the server reads it). */
export function parseScene(value: unknown): Scene {
  if (!value || typeof value !== "object") return DEFAULT_SCENE;
  const v = value as { layout?: unknown; focus?: unknown };
  if (v.layout !== "grid" && v.layout !== "spotlight" && v.layout !== "screen") return DEFAULT_SCENE;
  return { layout: v.layout, ...(typeof v.focus === "string" ? { focus: v.focus } : {}) };
}

/** A video on the stage, in join order. */
export interface StageVideo {
  id: string;
  owner: string;
  screen: boolean;
  host: boolean;
}

/** A tile as fractions of the canvas: x, y, width, height (0–1). */
export type Box = [number, number, number, number];

const MAX_TILES = 9;
const MAX_THUMBS = 4;

/** The server's canvas for an orientation (720p), so tiles round the same way. */
const canvas = (landscape: boolean): [number, number] => (landscape ? [1280, 720] : [720, 1280]);
const even = (v: number) => Math.floor(v) & ~1;

/** The server's `grid`, as fractions: a 1/64 gutter between and around two or more tiles. */
function grid(n: number, landscape: boolean): Box[] {
  if (n === 0) return [];
  if (n === 1) return [[0, 0, 1, 1]];
  let cols = 1;
  while (cols * cols < n) cols++;
  const rows = Math.ceil(n / cols);
  const [w, h] = canvas(landscape);
  const gap = even(Math.max(w, h) / 64);
  let [tw, th] = [even((w - gap * (cols + 1)) / cols), even((h - gap * (rows + 1)) / rows)];
  [tw, th] = landscape ? [Math.min(tw, even((th * 16) / 9)), Math.min(th, even((tw * 9) / 16))] : [Math.min(tw, even((th * 9) / 16)), Math.min(th, even((tw * 16) / 9))];
  const [sw, sh] = [tw + gap, th + gap];
  const [x0, y0] = [Math.floor((w - (sw * cols - gap)) / 2), Math.floor((h - (sh * rows - gap)) / 2)];
  // A partly filled last row is centred, as in Meet.
  const shift = (i: number) => (Math.floor(i / cols) + 1 === rows ? Math.floor(((cols * rows - n) * sw) / 2) : 0);
  return Array.from({ length: n }, (_, i) => [even(x0 + shift(i) + (i % cols) * sw) / w, even(y0 + Math.floor(i / cols) * sh) / h, tw / w, th / h] as Box);
}

/** The server's `stage`: a main tile and a strip sized for four beside it (below, on portrait), with the gutter. */
function stage(others: number, landscape: boolean): [Box, Box[]] {
  if (others === 0) return [[0, 0, 1, 1], []];
  const [w, h] = canvas(landscape);
  // Worked out on the landscape canvas (long × short), then swapped back.
  const [long, short] = [Math.max(w, h), Math.min(w, h)];
  const gap = even(long / 64);
  const sw = even((even((short - gap * (MAX_THUMBS + 1)) / MAX_THUMBS) * 16) / 9);
  const sh = even((sw * 9) / 16);
  const mw = even(Math.min(long - gap * 3 - sw, ((short - gap * 2) * 16) / 9));
  const mh = even((mw * 9) / 16);
  const count = Math.min(others, MAX_THUMBS);
  const y0 = Math.floor((short - (count * sh + (count - 1) * gap)) / 2);
  const box = ([x, y, bw, bh]: number[]): Box => (landscape ? [even(x!) / w, even(y!) / h, even(bw!) / w, even(bh!) / h] : [even(y!) / w, even(x!) / h, even(bh!) / w, even(bw!) / h]);
  return [box([gap, Math.floor((short - mh) / 2), mw, mh]), Array.from({ length: count }, (_, i) => box([long - gap - sw, y0 + i * (sh + gap), sw, sh]))];
}

function staged(main: StageVideo, others: StageVideo[], landscape: boolean): { id: string; box: Box }[] {
  const [big, strip] = stage(others.length, landscape);
  return [{ id: main.id, box: big }, ...others.map((v, i) => ({ id: v.id, box: strip[i]! }))];
}

/** Which videos are on the stage, in draw order (later on top), with their boxes. */
export function arrangeScene(scene: Scene, videos: StageVideo[], landscape: boolean): { id: string; box: Box }[] {
  if (scene.layout === "screen") {
    const screen = videos.find((v) => v.screen);
    if (!screen) return arrangeScene({ layout: "spotlight" }, videos, landscape);
    // The cameras, the presenter's first.
    const cameras = videos.filter((v) => !v.screen).sort((a, b) => Number(a.owner !== screen.owner) - Number(b.owner !== screen.owner));
    return staged(screen, cameras.slice(0, MAX_THUMBS), landscape);
  }
  if (scene.layout === "spotlight") {
    const cameras = videos.filter((v) => !v.screen);
    const pool = cameras.length ? cameras : videos;
    const main = (scene.focus && pool.find((v) => v.owner === scene.focus)) || pool.find((v) => v.host) || pool[0];
    if (!main) return [];
    return staged(main, pool.filter((v) => v !== main).slice(0, MAX_THUMBS), landscape);
  }
  const shown = videos.slice(0, MAX_TILES);
  const g = grid(shown.length, landscape);
  return shown.map((v, i) => ({ id: v.id, box: g[i]! }));
}
