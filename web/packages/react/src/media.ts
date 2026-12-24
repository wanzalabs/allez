import { type DeviceList, listDevices, type LocalTrack, type RemoteTrack } from "@allezrtc/client";
import { useEffect, useState } from "react";

import { useEmitterValue } from "./store.js";

/** What a track shows now. */
export interface TrackState {
  /** Muted (local) or paused by its publisher (remote). */
  muted: boolean;
  /** Portrait or landscape, if known. */
  orientation: "portrait" | "landscape" | undefined;
  /** Remote video: the simulcast layer received now. */
  layer: string | null | undefined;
  /** No longer published or received. */
  ended: boolean;
}

function isRemote(t: LocalTrack | RemoteTrack): t is RemoteTrack {
  return "owner" in t;
}

/** A track's live state: muted or paused, orientation, layer, ended. */
export function useTrackState(track: LocalTrack | RemoteTrack | undefined): TrackState {
  return useEmitterValue(track, ["muted", "stopped", "updated", "layer", "ended", "media"], (t) =>
    !t
      ? { muted: false, orientation: undefined, layer: undefined, ended: true }
      : isRemote(t)
        ? { muted: t.paused, orientation: t.orientation, layer: t.layer, ended: t.ended }
        : { muted: t.muted, orientation: undefined, layer: undefined, ended: !t.published },
  );
}

/**
 * Microphones, cameras and speakers, kept current as devices come and go.
 * Names show once the browser has a camera or mic permission.
 */
export function useDevices(): DeviceList {
  const [devices, setDevices] = useState<DeviceList>({ microphones: [], cameras: [], speakers: [] });
  useEffect(() => {
    const md = globalThis.navigator?.mediaDevices;
    if (!md) return;
    let live = true;
    const load = () => void listDevices().then((d) => live && setDevices(d), () => undefined);
    load();
    md.addEventListener("devicechange", load);
    return () => {
      live = false;
      md.removeEventListener("devicechange", load);
    };
  }, []);
  return devices;
}
