"use client";

import { Eye, EyeOff, MonitorUp, Mic, MicOff, Video } from "lucide-react";
import { useEffect, useState } from "react";

import type { Broadcast } from "./useBroadcast";
import { useMicLevel } from "./useMicLevel";
import { NO_MIC, type Settings, TEST_PATTERN, TEST_TONE } from "./types";
import type { LocalMedia } from "./useLocalMedia";

/** The sources list: what goes out, each with a show/hide toggle. */
export function SourcesSidebar({ settings, media, b, cameraOff, micOff, toggleCamera, toggleMic, children }: { settings: Settings; media: LocalMedia; b: Broadcast; cameraOff: boolean; micOff: boolean; toggleCamera: () => void; toggleMic: () => void; children?: React.ReactNode }) {
  const level = useMicLevel(micOff ? undefined : media.mic);
  const camName = settings.cameraId === TEST_PATTERN ? "Test pattern" : media.camera?.label || "Default camera";
  const micName = settings.micId === TEST_TONE ? "Test tone" : settings.micId === NO_MIC ? "None" : media.mic?.label || "Default microphone";
  return (
    <aside className="sidebar">
      <div style={{ display: "grid", gap: 8 }}>
      <div className="section-title">Sources</div>
      <div style={{ display: "grid", gap: 8 }}>
        <div className={`source${cameraOff ? " off" : ""}`}>
          <span className="ico">
            <Video size={16} />
          </span>
          <span className="label">
            <b>Camera</b>
            <span title={camName}>{camName}</span>
            {!cameraOff && <CaptureSize track={media.camera} />}
          </span>
          <button className="icon-btn" onClick={toggleCamera} title={cameraOff ? "Show camera" : "Hide camera"} aria-label={cameraOff ? "Show camera" : "Hide camera"}>
            {cameraOff ? <EyeOff size={16} /> : <Eye size={16} />}
          </button>
        </div>
        <div className={`source${micOff || !media.mic ? " off" : ""}`}>
          <span className="ico">{micOff ? <MicOff size={16} /> : <Mic size={16} />}</span>
          <span className="label">
            <b>Microphone</b>
            <span title={micName}>{micName}</span>
            <div className="level-bar">
              <div style={{ width: `${Math.round(level * 100)}%` }} />
            </div>
          </span>
          <button className="icon-btn" onClick={toggleMic} disabled={!media.mic} title={micOff ? "Unmute" : "Mute"} aria-label={micOff ? "Unmute microphone" : "Mute microphone"}>
            {micOff ? <MicOff size={16} /> : <Mic size={16} />}
          </button>
        </div>
        {b.screenMedia && (
          <div className="source">
            <span className="ico">
              <MonitorUp size={16} />
            </span>
            <span className="label">
              <b>Screen share</b>
              <span>{b.screenMedia.label || "Shared screen"}{b.startedAt ? "" : " · not sent yet"}</span>
            </span>
            <button className="icon-btn" onClick={() => void b.toggleScreen()} title="Stop sharing" aria-label="Stop sharing">
              <EyeOff size={16} />
            </button>
          </div>
        )}
      </div>
      </div>
      {children}
      {media.error && <p className="error">{media.error}</p>}
      {b.error && <p className="error">{b.error}</p>}
    </aside>
  );
}

/** What the camera really delivers (OBS shows this per source): the browser may give less than asked. */
function CaptureSize({ track }: { track: MediaStreamTrack | undefined }) {
  const [size, setSize] = useState<string>();
  useEffect(() => {
    if (!track) return setSize(undefined);
    const read = () => {
      const { width, height, frameRate } = track.getSettings();
      setSize(width && height ? `${width}×${height}${frameRate ? ` · ${Math.round(frameRate)} fps` : ""}` : undefined);
    };
    read();
    // Some cameras settle on their size a moment after starting.
    const timer = setInterval(read, 2000);
    return () => clearInterval(timer);
  }, [track]);
  return size ? <span className="capture-size">{size}</span> : null;
}
