"use client";

import { canChooseSpeaker } from "@allezrtc/client";
import { useDevices } from "@allezrtc/react";
import { Mic, Monitor, Smartphone, Video, Volume2 } from "lucide-react";

import { NO_MIC, type Orientation, type Settings, TEST_PATTERN, TEST_TONE } from "./types";

/** Format and device fields (pre-join and the settings dialog). */
export function DeviceFields({ settings, change }: { settings: Settings; change: (next: Partial<Settings>) => void }) {
  const { cameras, microphones, speakers } = useDevices();
  const real = (list: MediaDeviceInfo[]) => list.filter((d) => d.deviceId && d.deviceId !== "default");
  const name = (d: MediaDeviceInfo, i: number, what: string) => d.label || `${what} ${i + 1}`;
  return (
    <>
      <div className="field">
        <span>Format</span>
        <div className="segmented" role="radiogroup" aria-label="Format">
          {(
            [
              ["portrait", <Smartphone key="p" size={16} />, "Vertical 9:16"],
              ["landscape", <Monitor key="l" size={16} />, "Horizontal 16:9"],
            ] as [Orientation, React.ReactNode, string][]
          ).map(([o, icon, label]) => (
            <button key={o} type="button" role="radio" aria-checked={settings.orientation === o} onClick={() => change({ orientation: o })}>
              {icon}
              {label}
            </button>
          ))}
        </div>
      </div>
      <label className="field">
        <span>Camera</span>
        <div className="select-wrap">
          <Video size={16} />
          <select className="select" value={settings.cameraId} onChange={(e) => change({ cameraId: e.target.value })}>
            <option value="">Default camera</option>
            {real(cameras).map((d, i) => (
              <option key={d.deviceId} value={d.deviceId}>
                {name(d, i, "Camera")}
              </option>
            ))}
            <option value={TEST_PATTERN}>Test pattern</option>
          </select>
        </div>
      </label>
      <label className="field">
        <span>Microphone</span>
        <div className="select-wrap">
          <Mic size={16} />
          <select className="select" value={settings.micId} onChange={(e) => change({ micId: e.target.value })}>
            <option value="">Default microphone</option>
            {real(microphones).map((d, i) => (
              <option key={d.deviceId} value={d.deviceId}>
                {name(d, i, "Microphone")}
              </option>
            ))}
            <option value={TEST_TONE}>Test tone</option>
            <option value={NO_MIC}>No microphone</option>
          </select>
        </div>
      </label>
      <label className="field">
        <span>Speaker</span>
        <div className="select-wrap">
          <Volume2 size={16} />
          <select className="select" value={settings.speakerId} disabled={!canChooseSpeaker()} onChange={(e) => change({ speakerId: e.target.value })}>
            <option value="">{canChooseSpeaker() ? "Default speaker" : "System default (this browser can't choose)"}</option>
            {real(speakers).map((d, i) => (
              <option key={d.deviceId} value={d.deviceId}>
                {name(d, i, "Speaker")}
              </option>
            ))}
          </select>
        </div>
      </label>
    </>
  );
}
