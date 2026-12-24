"use client";

import { Mic, MicOff, MonitorUp, Settings as Gear, Video, VideoOff } from "lucide-react";

import { Control } from "@/ui/Control";

/** The media controls under the canvas. */
export function ControlBar({ micOff, cameraOff, sharing, level, toggleMic, toggleCamera, toggleScreen, openSettings }: { micOff: boolean; cameraOff: boolean; sharing: boolean; level: number; toggleMic: () => void; toggleCamera: () => void; toggleScreen: () => void; openSettings: () => void }) {
  return (
    <div className="control-bar">
      <Control icon={micOff ? <MicOff size={20} /> : <Mic size={20} />} label={micOff ? "Unmute" : "Mute"} off={micOff} level={micOff ? 0 : level} onClick={toggleMic} />
      <Control icon={cameraOff ? <VideoOff size={20} /> : <Video size={20} />} label={cameraOff ? "Start video" : "Stop video"} off={cameraOff} onClick={toggleCamera} />
      <Control icon={<MonitorUp size={20} />} label={sharing ? "Stop sharing" : "Share screen"} active={sharing} onClick={toggleScreen} title={sharing ? "Stop sharing your screen" : "Share a screen, window or tab"} />
      <Control icon={<Gear size={20} />} label="Settings" onClick={openSettings} />
    </div>
  );
}
