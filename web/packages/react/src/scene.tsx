import { arrangeScene, type Orientation, parseScene, type Scene, SCENE_KEY, type StageVideo } from "@allezrtc/client";
import { type CSSProperties, type ReactNode, useCallback } from "react";

import { VideoTrack } from "./components.js";
import { useLocalTracks, useParticipants, useRemoteTracks, useSelf, useSharedState } from "./hooks.js";

/**
 * The room's scene: the layout a host picked, which the
 * composite, restreams and every `SceneStage` follow. `setScene` needs the
 * `state:write:scene` capability (hosts have it).
 */
export function useScene(): { scene: Scene; setScene: (scene: Scene) => Promise<void> } {
  const { entry, state } = useSharedState(SCENE_KEY);
  const setScene = useCallback(
    async (next: Scene) => {
      await state.update(SCENE_KEY, () => ({ layout: next.layout, ...(next.focus ? { focus: next.focus } : {}) }));
    },
    [state],
  );
  return { scene: parseScene(entry?.value), setScene };
}

export interface SceneStageProps {
  /** The live's shape; by default the first host's camera's, else portrait. */
  orientation?: Orientation;
  /** A tile's label; the person's name by default. Return null for none. */
  label?: (video: { userId: string; name: string; screen: boolean }) => ReactNode;
  /** Gutters and empty areas. */
  background?: string;
  style?: CSSProperties;
  className?: string;
}

/**
 * The stage as the host set it: the same arrangement as the room's
 * recordings and restreams (Grid, Spotlight or Presentation), in a box of
 * the live's shape that fits its container. Shows everyone's cameras and
 * screen shares, yours included.
 */
export function SceneStage({ orientation, label, background = "#000", style, className }: SceneStageProps) {
  const { scene } = useScene();
  const people = useParticipants();
  const self = useSelf();
  const remote = useRemoteTracks().filter((t) => t.kind === "video");
  const local = useLocalTracks().filter((t) => t.mediaTrack.kind === "video");
  const who = new Map(people.map((p) => [p.user_id, p]));
  const host = (id: string) => who.get(id)?.role === "host";
  const order = (id: string) => who.get(id)?.idx ?? Number.MAX_SAFE_INTEGER;
  const me = self?.user_id ?? "";
  const tracks = [
    ...remote.map((t) => ({ id: t.trackId, owner: t.owner, screen: t.source === "screen", render: () => <VideoTrack track={t} fit={t.source === "screen" ? "contain" : "cover"} style={fill} /> })),
    ...local.map((t) => ({ id: t.trackId, owner: me, screen: t.source === "screen", render: () => <VideoTrack track={t} fit={t.source === "screen" ? "contain" : "cover"} mirror={t.source === "camera"} style={fill} /> })),
  ].sort((a, b) => order(a.owner) - order(b.owner) || Number(a.screen) - Number(b.screen));
  const shape = orientation ?? remote.find((t) => t.source === "camera" && host(t.owner))?.orientation ?? "portrait";
  const videos: StageVideo[] = tracks.map((t) => ({ id: t.id, owner: t.owner, screen: t.screen, host: host(t.owner) }));
  const byId = new Map(tracks.map((t) => [t.id, t]));
  const placed = arrangeScene(scene, videos, shape === "landscape");
  return (
    <div className={className} style={{ position: "relative", aspectRatio: shape === "landscape" ? "16 / 9" : "9 / 16", maxWidth: "100%", maxHeight: "100%", background, overflow: "hidden", ...style }}>
      {placed.map(({ id, box: [x, y, w, h] }, i) => {
        const t = byId.get(id)!;
        const name = who.get(t.owner)?.name ?? t.owner;
        const text = label ? label({ userId: t.owner, name, screen: t.screen }) : name;
        return (
          <div key={id} style={{ position: "absolute", left: `${x * 100}%`, top: `${y * 100}%`, width: `${w * 100}%`, height: `${h * 100}%`, zIndex: i, overflow: "hidden", background: placed.length > 1 ? "#111" : background, borderRadius: placed.length > 1 ? 6 : 0 }}>
            {t.render()}
            {text != null && <span style={chip}>{text}</span>}
          </div>
        );
      })}
    </div>
  );
}

const fill: CSSProperties = { width: "100%", height: "100%", display: "block" };
const chip: CSSProperties = { position: "absolute", left: 6, bottom: 6, padding: "2px 6px", borderRadius: 4, background: "rgba(0,0,0,0.6)", color: "#fff", font: "500 11px system-ui, sans-serif" };
