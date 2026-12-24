"use client";

import { VideoOff } from "lucide-react";
import { type ReactNode, useEffect, useRef } from "react";

import type { Orientation } from "./types";

/** The host's own picture, in a frame of the chosen format; "camera off" when there's none. */
export function LocalPreview({ track, orientation, mirror, children }: { track: MediaStreamTrack | undefined; orientation: Orientation; mirror?: boolean; children?: ReactNode }) {
  const ref = useRef<HTMLVideoElement>(null);
  useEffect(() => {
    if (ref.current) ref.current.srcObject = track ? new MediaStream([track]) : null;
  }, [track]);
  return (
    <div className={`frame ${orientation}`}>
      <video ref={ref} autoPlay playsInline muted style={{ visibility: track ? "visible" : "hidden", ...(mirror ? { transform: "scaleX(-1)" } : {}) }} />
      {!track && (
        <div className="empty">
          <div style={{ display: "grid", justifyItems: "center", gap: 8 }}>
            <VideoOff size={28} />
            Camera is off
          </div>
        </div>
      )}
      {children}
    </div>
  );
}
