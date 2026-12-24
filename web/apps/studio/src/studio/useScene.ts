"use client";

import type { Scene, SceneLayout } from "@allezrtc/client";
import { useEffect, useRef } from "react";

export { useScene } from "@allezrtc/react";

/**
 * When someone starts sharing a screen, switch to
 * Presentation; when the share ends, go back to the layout before it.
 * Only on a change of `sharing`, so the host can still pick another
 * layout while a screen is shared. Until `joined` nothing is known: a share
 * that was on before we came isn't a change.
 */
export function usePresentOnShare(joined: boolean, sharing: boolean, scene: Scene, setScene: (s: Scene) => Promise<void>, onError: (e: unknown) => void): void {
  const was = useRef<boolean>(undefined);
  const before = useRef<SceneLayout>("grid");
  useEffect(() => {
    if (!joined || sharing === was.current) return;
    const first = was.current === undefined;
    was.current = sharing;
    if (first) return;
    if (sharing && scene.layout !== "screen") {
      before.current = scene.layout;
      setScene({ layout: "screen" }).catch(onError);
    } else if (!sharing && scene.layout === "screen") {
      setScene({ layout: before.current, ...(before.current === "spotlight" && scene.focus ? { focus: scene.focus } : {}) }).catch(onError);
    }
  }, [joined, sharing, scene, setScene, onError]);
}
