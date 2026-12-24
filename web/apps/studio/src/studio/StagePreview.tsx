"use client";

import type { RemoteTrack } from "@allezrtc/client";
import { VideoTrack } from "@allezrtc/react";
import { type ReactNode, useEffect, useRef } from "react";

import { Avatar } from "@/ui/Avatar";

import { LocalPreview } from "./LocalPreview";
import { arrangeScene, type Scene, type StageVideo } from "@allezrtc/client";
import type { Orientation } from "./types";

/** A video the stage can show: the host's camera, their screen share, or a guest's. */
export interface StageSource extends StageVideo {
  name: string;
  /** Join order (the participant's index): the server arranges by it. */
  order: number;
  render: () => ReactNode;
}

export function localSources(opts: { selfId: string; order: number; name: string; camera: MediaStreamTrack | undefined; mirror: boolean; orientation: Orientation; screen: MediaStreamTrack | undefined }): StageSource[] {
  const out: StageSource[] = [];
  if (opts.camera) out.push({ id: "self-camera", owner: opts.selfId, screen: false, host: true, name: opts.name, order: opts.order, render: () => <LocalPreview track={opts.camera} orientation={opts.orientation} mirror={opts.mirror} /> });
  if (opts.screen) out.push({ id: "self-screen", owner: opts.selfId, screen: true, host: true, name: `${opts.name} (screen)`, order: opts.order, render: () => <RawVideo track={opts.screen!} /> });
  return out;
}

export function remoteSources(tracks: RemoteTrack[], who: (id: string) => { name: string; host: boolean; order: number }): StageSource[] {
  return tracks.filter((t) => t.kind === "video").map((t) => ({ id: t.trackId, owner: t.owner, screen: t.source === "screen", ...who(t.owner), render: () => (t.paused ? <CameraOff id={t.owner} name={who(t.owner).name} /> : <VideoTrack track={t} fit={t.source === "screen" ? "contain" : "cover"} style={{ width: "100%", height: "100%" }} />) }));
}

/** The stage in the scene's layout, as recordings and restreams draw it; click a small tile to spotlight that person. */
export function StagePreview({ scene, sources, orientation, badge, spotlight }: { scene: Scene; sources: StageSource[]; orientation: Orientation; badge: ReactNode; spotlight: (owner: string) => void }) {
  // The server's order: join order, a camera before the same person's screen.
  const ordered = [...sources].sort((a, b) => a.order - b.order || Number(a.screen) - Number(b.screen));
  const placed = arrangeScene(scene, ordered, orientation === "landscape");
  const byId = new Map(sources.map((s) => [s.id, s]));
  return (
    <div className={`frame stage ${orientation}`}>
      {placed.length === 0 && <div className="empty">Nobody on camera</div>}
      {placed.map(({ id, box: [x, y, w, h] }, i) => {
        const s = byId.get(id)!;
        const multi = placed.length > 1;
        // In spotlight, a person in the strip can be put in the main tile.
        const pick = scene.layout === "spotlight" && i > 0;
        return (
          <div key={id} className={`stage-tile${multi ? " cell" : ""}${pick ? " pick" : ""}`} style={{ left: `${x * 100}%`, top: `${y * 100}%`, width: `${w * 100}%`, height: `${h * 100}%`, zIndex: i }} onClick={pick ? () => spotlight(s.owner) : undefined} title={pick ? `Spotlight ${s.name}` : undefined}>
            {s.render()}
            <span className={`name-chip tile-name${w < 0.3 ? " tiny" : ""}`}>{s.name}</span>
          </div>
        );
      })}
      <div className="overlay-tl" style={{ zIndex: 20 }}>
        {badge}
      </div>
    </div>
  );
}

/** In place of a video that's off: its last picture would look like a frozen one. */
function CameraOff({ id, name }: { id: string; name: string }) {
  return (
    <div className="tile-off">
      <Avatar id={id} name={name} size={56} />
    </div>
  );
}

/** A local capture, shown before (and while) it is sent. */
function RawVideo({ track }: { track: MediaStreamTrack }) {
  const ref = useRef<HTMLVideoElement>(null);
  useEffect(() => {
    if (ref.current) ref.current.srcObject = new MediaStream([track]);
  }, [track]);
  return <video ref={ref} autoPlay muted playsInline style={{ width: "100%", height: "100%", objectFit: "contain", display: "block" }} />;
}
