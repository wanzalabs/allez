"use client";

import { arrangeScene, type Scene, type SceneLayout, type StageVideo } from "@allezrtc/client";
import type { Orientation } from "./types";

const LAYOUTS: { layout: SceneLayout; label: string; hint: string }[] = [
  { layout: "grid", label: "Grid", hint: "Everyone the same size" },
  { layout: "spotlight", label: "Spotlight", hint: "One person large, the others beside them" },
  { layout: "screen", label: "Presentation", hint: "The shared screen large, people beside it" },
];

// Sample people for the diagrams: a host, two guests, and a screen share.
const SAMPLE: StageVideo[] = [
  { id: "h", owner: "h", screen: false, host: true },
  { id: "a", owner: "a", screen: false, host: false },
  { id: "b", owner: "b", screen: false, host: false },
  { id: "s", owner: "h", screen: true, host: true },
];

/** A small picture of the layout, drawn with the same arithmetic as the stage and the recordings. */
function Diagram({ layout, orientation }: { layout: SceneLayout; orientation: Orientation }) {
  const landscape = orientation === "landscape";
  const [w, h] = landscape ? [48, 27] : [20, 36];
  const videos = layout === "grid" ? SAMPLE.slice(0, 3) : SAMPLE;
  return (
    <svg width={w} height={h} viewBox={`0 0 ${w} ${h}`} aria-hidden>
      <rect width={w} height={h} rx={3} fill="currentColor" opacity={0.12} />
      {arrangeScene({ layout }, videos, landscape).map(({ id, box: [x, y, bw, bh] }) => (
        <rect key={id} x={x * w} y={y * h} width={bw * w} height={bh * h} rx={1} fill="currentColor" opacity={id === "s" ? 0.95 : 0.6} />
      ))}
    </svg>
  );
}

/** The layout bar under the stage: what viewers, recordings and restreams see. Sharing a screen is a separate control. */
export function SceneBar({ scene, sharing, orientation, change }: { scene: Scene; sharing: boolean; orientation: Orientation; change: (layout: SceneLayout) => void }) {
  return (
    <div className="scene-bar" role="radiogroup" aria-label="Layout">
      {LAYOUTS.map(({ layout, label, hint }) => {
        const disabled = layout === "screen" && !sharing;
        return (
          <button key={layout} role="radio" aria-label={label} aria-checked={scene.layout === layout} className={`scene-btn${scene.layout === layout ? " on" : ""}`} disabled={disabled} title={disabled ? "Share a screen to present it" : hint} onClick={() => change(layout)}>
            <Diagram layout={layout} orientation={orientation} />
            {label}
          </button>
        );
      })}
    </div>
  );
}
