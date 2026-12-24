"use client";

import { RoomAudio, useRemoteTracks, useRoom, useSelf, useSendHealth, useTracks } from "@allezrtc/react";
import { AlertTriangle } from "lucide-react";
import { useCallback, useEffect, useRef, useState } from "react";

import { Dialog } from "@/ui/Dialog";

import { ControlBar } from "./ControlBar";
import { DeviceFields } from "./DeviceFields";
import { LocalPreview } from "./LocalPreview";
import { SceneBar } from "./SceneBar";
import { localSources, remoteSources, StagePreview } from "./StagePreview";
import { usePresentOnShare, useScene } from "./useScene";
import { RightPanel } from "./RightPanel";
import { SourcesSidebar } from "./SourcesSidebar";
import { StudioHeader } from "./StudioHeader";
import { type Settings, type Summary, TEST_PATTERN, type Workspace } from "./types";
import { useBroadcast } from "./useBroadcast";
import { useRoomLive } from "./useRoomLive";
import type { LocalMedia } from "./useLocalMedia";
import { useMicLevel } from "./useMicLevel";
import { useSessionStats } from "./useSessionStats";
import { Destinations } from "./Destinations";
import { RecordButton } from "./RecordButton";
import { running } from "./useOutputs";
import { useStudioOutputs } from "./useStudioOutputs";
import { useStudioToasts } from "./useStudioToasts";

/**
 * The studio: header; sources | canvas + controls | comments, guests,
 * viewers. You're in the room but not on air until "Go LIVE"; a live that
 * someone else is on can be managed from here all the same.
 */
export function StudioScreen({ workspace, settings, change, media, done }: { workspace: Workspace | undefined; settings: Settings; change: (next: Partial<Settings>) => void; media: LocalMedia; done: (s: Summary) => void }) {
  const room = useRoom();
  const b = useBroadcast(room, settings, media);
  const stats = useSessionStats(room);
  const [dialog, setDialog] = useState<"end" | "settings">();
  const ending = useRef<Summary["ended"] | undefined>(undefined);
  const guests = useRemoteTracks().filter((t) => t.kind === "video");
  const self = useSelf();
  const { scene, setScene } = useScene();
  const { live, since, others } = useRoomLive(b.startedAt);
  // Someone else's live, and we're not in the picture.
  const offAir = live && !b.startedAt;
  // Screen share is offered when anyone shares a screen (this Studio or a guest).
  // One we only prepared must not change the layout of a live that's on.
  const sharing = useTracks().some((t) => t.source === "screen") || (!!b.screenMedia && !offAir);
  usePresentOnShare(!!self, sharing, scene, setScene, (e) => b.setError(String(e)));
  // Measured once here (rates are per call) and shown in the header and over the canvas.
  const sending = useSendHealth(b.startedAt ? b.camera : undefined, b.startedAt ? b.mic : undefined);
  const poor = sending?.health.grade === "poor";
  const report = useStudioToasts(room, b.error);
  const out = useStudioOutputs(room, settings.room, settings.orientation, { live, onAir: !!b.startedAt, others: others.length > 0, host: b.startedAt ? self?.user_id : others[0]?.user_id }, report);

  // The camera toggle releases the device (useLocalMedia) and the sent
  // track follows (useBroadcast); the mic toggle mutes.
  const cameraOff = !!settings.cameraOff;
  const micOff = b.startedAt ? b.micOff : !!settings.micOff;
  const level = useMicLevel(micOff ? undefined : media.mic);
  const toggleCamera = useCallback(() => {
    // Pause what's sent before the device goes.
    if (!cameraOff && b.camera && !b.camera.muted) void b.camera.mute();
    change({ cameraOff: !cameraOff });
  }, [b.camera, cameraOff, change]);
  const toggleMic = useCallback(() => {
    if (b.mic) void (b.micOff ? b.mic.unmute() : b.mic.mute());
    change({ micOff: !micOff });
  }, [b.mic, b.micOff, micOff, change]);

  useEffect(
    () =>
      room.on("disconnected", (d) =>
        done({ room: settings.room, startedAt: since, endedAt: Date.now(), peakViewers: stats.current.peakViewers, messages: stats.current.messages, ended: ending.current ?? (d.reason === "left" ? "left" : d.reason === "ended" ? "ended" : "lost"), recordings: out.recordings, recording: running(out.recording) }),
      ),
    [room, done, settings.room, since, stats, out.recordings, out.recording],
  );

  async function endLive() {
    ending.current = "ended";
    setDialog(undefined);
    await room.moderation.endRoom().catch(() => room.leave());
  }

  return (
    <div className="studio">
      <StudioHeader
        workspace={workspace}
        room={settings.room}
        name={settings.name}
        since={live ? since : undefined}
        onAir={!!b.startedAt}
        others={others.length > 0}
        canGoLive={!!media.camera || !!media.mic}
        sending={sending}
        extra={<RecordButton recording={out.recording} canRecord={live} host={b.startedAt ? undefined : others[0]?.name} start={(scope) => void out.record(scope)} stop={() => void out.stopRecording()} />}
        onGoLive={() => void b.goLive()}
        onEnd={() => setDialog("end")}
        onLeave={() => {
          ending.current = "left";
          void room.leave();
        }}
        onSettings={() => setDialog("settings")}
      />
      <div className="studio-body">
        <SourcesSidebar settings={settings} media={media} b={b} cameraOff={cameraOff} micOff={micOff} toggleCamera={toggleCamera} toggleMic={toggleMic}>
          {offAir && (
            <div className="off-air">
              <div className="section-title">Your camera</div>
              <LocalPreview track={cameraOff ? undefined : media.camera} orientation={settings.orientation} mirror={settings.cameraId !== TEST_PATTERN} />
              <p className="faint">Only you see this until you go on air.</p>
            </div>
          )}
          <Destinations list={out.destinations} outputOf={out.outputOf} others={out.elsewhere} busy={out.busy} live={live} stop={out.stopOutput} toggle={out.toggle} add={out.add} remove={out.remove} />
        </SourcesSidebar>
        <div className="canvas-col">
          <div className="canvas">
            <StagePreview
              scene={scene}
              orientation={settings.orientation}
              sources={[...(offAir ? [] : localSources({ selfId: self?.user_id ?? "me", order: self?.idx ?? 0, name: settings.name, camera: cameraOff ? undefined : media.camera, mirror: settings.cameraId !== TEST_PATTERN, orientation: settings.orientation, screen: b.screenMedia })), ...remoteSources(guests, (id) => {
                const p = room.participants.get(id);
                return { name: p?.name ?? id, host: p?.role === "host", order: p?.idx ?? Number.MAX_SAFE_INTEGER };
              })]}
              spotlight={(owner) => void setScene({ layout: "spotlight", focus: owner }).catch((e: unknown) => b.setError(String(e)))}
              badge={
                <>
                  {live ? <span className="badge live">LIVE</span> : <span className="badge">Preview · not live</span>}
                  {poor && (
                    <span className="health-alert" role="alert" style={{ position: "static", transform: "none" }}>
                      <AlertTriangle size={16} /> {sending.health.issues[0] ?? "Stream health is poor"}
                    </span>
                  )}
                </>
              }
            />
            <SceneBar scene={scene} sharing={sharing} orientation={settings.orientation} change={(layout) => void setScene({ layout, ...(layout === "spotlight" && scene.focus ? { focus: scene.focus } : {}) }).catch((e: unknown) => b.setError(String(e)))} />
          </div>
          <ControlBar micOff={micOff} cameraOff={cameraOff} sharing={!!b.screenMedia} level={level} toggleMic={toggleMic} toggleCamera={toggleCamera} toggleScreen={() => void b.toggleScreen()} openSettings={() => setDialog("settings")} />
        </div>
        <RightPanel report={report} />
      </div>
      <RoomAudio {...(settings.speakerId ? { speaker: settings.speakerId } : {})} />
      {dialog === "end" && (
        <Dialog title="End LIVE for everyone?" onClose={() => setDialog(undefined)}>
          <p className="muted">Your viewers and guests will be disconnected and the room will close. This can't be undone.</p>
          <div className="actions">
            <button className="btn ghost" onClick={() => setDialog(undefined)} autoFocus>
              Cancel
            </button>
            <button className="btn live" onClick={() => void endLive()}>
              End LIVE
            </button>
          </div>
        </Dialog>
      )}
      {dialog === "settings" && (
        <Dialog title="Settings" onClose={() => setDialog(undefined)}>
          <DeviceFields settings={settings} change={change} />
          {b.startedAt && <p className="faint">Changes apply while live: viewers switch over without a reconnect.</p>}
          <div className="actions">
            <button className="btn primary" onClick={() => setDialog(undefined)}>
              Done
            </button>
          </div>
        </Dialog>
      )}
    </div>
  );
}
