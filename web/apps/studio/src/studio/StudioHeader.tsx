"use client";

import { type SendHealth, useCounts, useParticipants } from "@allezrtc/react";
import { Clock, Eye, Radio, Settings as Gear } from "lucide-react";
import { useEffect, useState } from "react";

import { StreamHealth } from "./StreamHealth";
import { clock } from "./Summary";
import type { Workspace } from "./types";
import { ProjectName } from "./ProjectName";

/**
 * `since`: the room is live, whoever is on air. `onAir`: this Studio is.
 * `others`: another host is, so leaving doesn't end anything.
 */
interface Props {
  workspace: Workspace | undefined;
  room: string;
  name: string;
  since: number | undefined;
  onAir: boolean;
  others: boolean;
  canGoLive: boolean;
  sending: SendHealth | undefined;
  extra?: React.ReactNode;
  onGoLive: () => void;
  onEnd: () => void;
  onLeave: () => void;
  onSettings: () => void;
}

/** Title and status on the left; viewers, time and connection on the right; then settings and the main action. */
export function StudioHeader({ workspace, room, name, since, onAir, others, canGoLive, sending, extra, onGoLive, onEnd, onLeave, onSettings }: Props) {
  const counts = useCounts();
  const people = useParticipants();
  const viewers = counts?.viewers ?? people.filter((p) => p.role === "audience").length;
  const [now, setNow] = useState(Date.now());
  useEffect(() => {
    const t = setInterval(() => setNow(Date.now()), 1000);
    return () => clearInterval(t);
  }, []);
  return (
    <header className="studio-header">
      <span className="brand">
        <span className="mark">
          <Radio size={15} />
        </span>
      </span>
      <div className="title">
        <span className="where">
          <b>{room}</b>
          {workspace && <ProjectName project={workspace.project} />}
        </span>
        {since ? <span className="badge live">LIVE</span> : <span className="badge">Not live</span>}
        {since && !onAir && <span className="badge">You're not on air</span>}
      </div>
      <div className="stats">
        <span className="stat" title="Viewers now">
          <Eye size={16} /> {viewers}
        </span>
        <span className="stat" title="Time live">
          <Clock size={16} /> {since ? clock(now - since) : "0:00:00"}
        </span>
        <StreamHealth sending={sending} live={onAir} />
      </div>
      {extra}
      <button className="icon-btn" onClick={onSettings} title="Settings" aria-label="Settings">
        <Gear size={18} />
      </button>
      {(others || !onAir) && (
        <button className="btn ghost" onClick={onLeave} title={since ? "The live goes on without you" : undefined}>
          Leave
        </button>
      )}
      {!onAir && (
        <button className={`btn${since ? "" : " live"}`} onClick={onGoLive} disabled={!canGoLive} title={!canGoLive ? "Turn on your camera or microphone first" : since ? `Join the live on camera as ${name}` : `Go live as ${name}`}>
          {since ? "Go on air" : "Go LIVE"}
        </button>
      )}
      {since && (
        <button className="btn live" onClick={onEnd}>
          End LIVE
        </button>
      )}
    </header>
  );
}
