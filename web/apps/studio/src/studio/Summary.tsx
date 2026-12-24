"use client";

import { CheckCircle2 } from "lucide-react";

import { RecordingDownload } from "./RecordingDownload";
import type { Summary as Result } from "./types";

export const clock = (ms: number) => {
  const s = Math.max(0, Math.round(ms / 1000));
  return `${Math.floor(s / 3600)}:${String(Math.floor(s / 60) % 60).padStart(2, "0")}:${String(s % 60).padStart(2, "0")}`;
};

/** After the live: duration, peak viewers, comments. */
export function Summary({ result, again }: { result: Result; again: () => void }) {
  const title = !result.startedAt || result.ended === "left" ? "You left the studio" : result.ended === "lost" ? "Connection lost" : "Your LIVE has ended";
  // Left while the live goes on: a recording that's still going has no file yet.
  const goesOn = result.ended === "left" && !!result.startedAt;
  const recordings = goesOn && result.recording ? result.recordings.slice(0, -1) : result.recordings;
  return (
    <div className="summary">
      <div className="card">
        <div style={{ display: "grid", gap: 8, justifyItems: "start" }}>
          <CheckCircle2 size={28} color="var(--ok)" />
          <h1 style={{ fontSize: 22 }}>{title}</h1>
          <p className="muted">Room {result.room}</p>
          {goesOn && <p className="muted">The live goes on{result.recording ? ", and is still being recorded" : ""}. You can come back to it from Live now.</p>}
        </div>
        <div className="metrics">
          <div className="metric">
            <b>{result.startedAt ? clock(result.endedAt - result.startedAt) : "—"}</b>
            <span>{goesOn ? "Live so far" : "Duration"}</span>
          </div>
          <div className="metric">
            <b>{result.peakViewers}</b>
            <span>Peak viewers</span>
          </div>
          <div className="metric">
            <b>{result.messages}</b>
            <span>Comments</span>
          </div>
        </div>
        {recordings.map((r, i) => (
          <RecordingDownload key={r.id} room={result.room} id={r.id} title={`Recording${recordings.length > 1 ? ` ${i + 1}` : ""}${r.scope === "host" ? " · Host only" : ""}`} />
        ))}
        <button className="btn primary lg block" onClick={again}>
          Back to the studio setup
        </button>
      </div>
    </div>
  );
}
