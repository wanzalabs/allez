"use client";

import { captureScreen, type LocalTrack, type Room } from "@allezrtc/client";
import { useTrackState } from "@allezrtc/react";
import { useCallback, useEffect, useRef, useState } from "react";

import type { Settings } from "./types";
import type { LocalMedia } from "./useLocalMedia";

/** What the host sends: go live, mute, share the screen, follow device and format changes. */
export function useBroadcast(room: Room, settings: Settings, media: LocalMedia) {
  const [camera, setCamera] = useState<LocalTrack>();
  const [mic, setMic] = useState<LocalTrack>();
  // The shared screen: captured any time (backstage),
  // sent once live. `screenMedia` is the capture, `screen` what's sent.
  const [screenMedia, setScreenMedia] = useState<MediaStreamTrack>();
  const [screen, setScreen] = useState<LocalTrack>();
  const screenRef = useRef<LocalTrack>(undefined);
  screenRef.current = screen;
  const [startedAt, setStartedAt] = useState<number>();
  const [error, setError] = useState<string>();
  const cameraOff = useTrackState(camera).muted;
  const micOff = useTrackState(mic).muted;
  const fail = (what: string) => (e: unknown) => setError(`${what}: ${e instanceof Error ? e.message : String(e)}`);

  // Live, the camera follows the captured track: a new capture (device,
  // format, or the camera turned back on) is swapped in without
  // renegotiation and unpaused; no capture (camera off) pauses it.
  // Going live with the camera off publishes it when it comes on.
  useEffect(() => {
    if (!startedAt) return;
    if (camera && media.camera) {
      // Only on a new capture: a moderator's mute stays.
      const next = media.camera;
      if (camera.mediaTrack !== next) void camera.replace(next).then(() => (camera.muted ? camera.unmute() : undefined)).catch(fail("Camera"));
    } else if (camera && !media.camera) {
      if (!camera.muted) void camera.mute().catch(fail("Camera"));
    } else if (!camera && media.camera) {
      void room.publish(media.camera, { source: "camera", orientation: settings.orientation }).then(setCamera, fail("Camera"));
    }
  }, [camera, media.camera, startedAt, room, settings.orientation]);
  useEffect(() => {
    if (!startedAt) return;
    if (mic && media.mic && mic.mediaTrack !== media.mic) void mic.replace(media.mic).catch(fail("Microphone"));
    else if (mic && !media.mic) {
      void mic.stop();
      setMic(undefined);
    } else if (!mic && media.mic) void room.publish(media.mic, { source: "microphone" }).then(setMic, fail("Microphone"));
  }, [mic, media.mic, startedAt, room]);

  const goLive = useCallback(async () => {
    setError(undefined);
    try {
      if (media.camera) setCamera(await room.publish(media.camera, { source: "camera", orientation: settings.orientation }));
      if (media.mic) setMic(await room.publish(media.mic, { source: "microphone", muted: !!settings.micOff }));
      if (screenMedia) setScreen(await room.publish(screenMedia, { source: "screen" }));
      setStartedAt(Date.now());
    } catch (e) {
      fail("Couldn't go live")(e);
    }
  }, [room, media.camera, media.mic, screenMedia, settings.orientation, settings.micOff]);

  const stopScreen = useCallback(() => {
    void screenRef.current?.stop();
    setScreen(undefined);
    setScreenMedia((media) => {
      media?.stop();
      return undefined;
    });
  }, []);

  const toggleScreen = useCallback(async () => {
    if (screenMedia) return stopScreen();
    try {
      const { video } = await captureScreen();
      // "Stop sharing" in the browser's own bar ends it too.
      video.addEventListener("ended", stopScreen);
      setScreenMedia(video);
      if (startedAt) setScreen(await room.publish(video, { source: "screen" }));
    } catch (e) {
      if (!(e instanceof DOMException && e.name === "NotAllowedError")) fail("Screen share")(e);
    }
  }, [room, screenMedia, startedAt, stopScreen]);

  return { camera, mic, screen, screenMedia, startedAt, error, setError, cameraOff, micOff, goLive, toggleScreen };
}

export type Broadcast = ReturnType<typeof useBroadcast>;
