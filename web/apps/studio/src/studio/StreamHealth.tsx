"use client";

import { type SendHealth, useConnectionState } from "@allezrtc/react";
import { Activity, ChevronDown, Wifi, WifiOff } from "lucide-react";
import { useEffect, useRef, useState } from "react";

const LABEL = { excellent: "Excellent", good: "Good", poor: "Poor" } as const;

/**
 * Stream health in the header: before going live, the connection; once live, a grade from what the
 * browser actually sends, with a details card on click.
 */
export function StreamHealth({ sending, live }: { sending: SendHealth | undefined; live: boolean }) {
  const state = useConnectionState();
  const [open, setOpen] = useState(false);
  const box = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!open) return;
    const close = (e: MouseEvent) => !box.current?.contains(e.target as Node) && setOpen(false);
    document.addEventListener("mousedown", close);
    return () => document.removeEventListener("mousedown", close);
  }, [open]);

  if (state !== "connected") {
    const lost = state === "disconnected" || state === "idle";
    return (
      <span className="stat health" data-grade={lost ? "poor" : "good"} title="Connection to the server">
        {lost ? <WifiOff size={16} /> : <Wifi size={16} />} <span className="stat-label">{lost ? "Offline" : "Reconnecting…"}</span>
      </span>
    );
  }
  if (!live || !sending) {
    return (
      <span className="stat" title="Connected; stream health shows once you're live">
        <Wifi size={16} /> <span className="stat-label">Connected</span>
      </span>
    );
  }
  const { video, audio, health } = sending;
  return (
    <div className="health-wrap" ref={box}>
      <button className="stat health" data-grade={health.grade} onClick={() => setOpen((o) => !o)} aria-expanded={open} title="Stream health">
        <Activity size={16} /> <span className="stat-label">{LABEL[health.grade]}</span>
        {video && <span className="stat-label faint">{video.bitrateKbps + (audio?.bitrateKbps ?? 0)} kbps</span>}
        <ChevronDown size={14} />
      </button>
      {open && (
        <div className="health-card" role="dialog" aria-label="Stream health">
          <div className="health-head" data-grade={health.grade}>
            <b>Stream health: {LABEL[health.grade]}</b>
            <span className="faint">Updated every 2 seconds</span>
          </div>
          {health.issues.length > 0 && (
            <ul className="health-issues">
              {health.issues.map((i) => (
                <li key={i}>{i}</li>
              ))}
            </ul>
          )}
          <dl className="health-stats">
            <dt>Video bitrate</dt>
            <dd>{video ? `${video.bitrateKbps} kbps` : "—"}</dd>
            <dt>Resolution</dt>
            <dd>{video?.width ? `${video.width}×${video.height}${video.fps !== undefined ? ` · ${video.fps} fps` : ""}` : "—"}</dd>
            <dt>Quality layers sent</dt>
            <dd>{video?.layers ?? "—"}</dd>
            <dt>Audio bitrate</dt>
            <dd>{audio ? `${audio.bitrateKbps} kbps` : "—"}</dd>
            <dt>Packet loss</dt>
            <dd>{Math.max(video?.packetLossPct ?? 0, audio?.packetLossPct ?? 0)}%</dd>
            <dt>Latency (round trip)</dt>
            <dd>{video?.rttMs ?? audio?.rttMs ?? "—"}{video?.rttMs ?? audio?.rttMs ? " ms" : ""}</dd>
            <dt>Quality limited by</dt>
            <dd>{{ none: "Nothing", bandwidth: "Network", cpu: "Computer (CPU)", other: "Other" }[video?.limitedBy ?? "none"]}</dd>
          </dl>
        </div>
      )}
    </div>
  );
}
