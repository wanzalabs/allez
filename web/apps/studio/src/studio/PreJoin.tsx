"use client";

import { Mic, MicOff, Radio, Video, VideoOff } from "lucide-react";
import { type FormEvent, useState } from "react";

import { ROOM_ID } from "@/lib/room-id";
import { Control } from "@/ui/Control";

import { DeviceFields } from "./DeviceFields";
import { LiveNow, useLiveNow } from "./LiveNow";
import { LocalPreview } from "./LocalPreview";
import { ProjectName } from "./ProjectName";
import { type Settings, TEST_PATTERN, type Workspace } from "./types";
import type { LocalMedia } from "./useLocalMedia";
import { useMicLevel } from "./useMicLevel";

/** "Ready to go live?": preview with camera and mic toggles; the lives that are on; then the room, format and devices. */
export function PreJoin({ workspace, settings, change, media, enter }: { workspace: Workspace | undefined; settings: Settings; change: (next: Partial<Settings>) => void; media: LocalMedia; enter: () => void }) {
  const [touched, setTouched] = useState(false);
  const level = useMicLevel(settings.micOff ? undefined : media.mic);
  const roomOk = ROOM_ID.test(settings.room);
  const now = useLiveNow();
  const isLive = !!now.list?.rooms.some((r) => r.id === settings.room);
  function submit(e: FormEvent) {
    e.preventDefault();
    setTouched(true);
    if (roomOk) enter();
  }
  return (
    <form className="prejoin" onSubmit={submit}>
      <div className="stage-col">
        <LocalPreview track={settings.cameraOff ? undefined : media.camera} orientation={settings.orientation} mirror={settings.cameraId !== TEST_PATTERN}>
          <div className="overlay-bl">
            <span className="name-chip">{settings.name || "You"}</span>
          </div>
        </LocalPreview>
        <div className="controls">
          <Control icon={settings.micOff ? <MicOff size={20} /> : <Mic size={20} />} label={settings.micOff ? "Mic off" : "Mic on"} off={settings.micOff} level={level} onClick={() => change({ micOff: !settings.micOff })} />
          <Control icon={settings.cameraOff ? <VideoOff size={20} /> : <Video size={20} />} label={settings.cameraOff ? "Camera off" : "Camera on"} off={settings.cameraOff} onClick={() => change({ cameraOff: !settings.cameraOff })} />
        </div>
      </div>
      <aside>
        <span className="brand">
          <span className="mark">
            <Radio size={15} />
          </span>
          Allez Studio
        </span>
        {workspace && (
          <div className="in-project">
            <ProjectName project={workspace.project} />
            <a href={workspace.consoleUrl}>Back to the console</a>
          </div>
        )}
        <div style={{ display: "grid", gap: 6 }}>
          <h1>Ready to go live?</h1>
          <p className="muted">Check how you look and sound. You'll enter the studio first; nobody sees you until you go live.</p>
        </div>
        <LiveNow
          now={now}
          open={(room) => {
            change({ room });
            enter();
          }}
        />
        <label className="field">
          <span>Display name</span>
          <input className="input" value={settings.name} onChange={(e) => change({ name: e.target.value })} maxLength={64} />
        </label>
        <label className="field">
          <span>Room</span>
          <input className="input" value={settings.room} onChange={(e) => change({ room: e.target.value })} placeholder="e.g. friday-show" aria-invalid={touched && !roomOk} />
          {touched && !roomOk && <span className="error">Use letters, digits, '.', '_' or '-'.</span>}
          {isLive && <span className="faint">This room is live. You'll join it without going on air.</span>}
        </label>
        <DeviceFields settings={settings} change={change} />
        {media.error && <p className="error">{media.error}</p>}
        <button className="btn primary lg block">Enter studio</button>
      </aside>
    </form>
  );
}
