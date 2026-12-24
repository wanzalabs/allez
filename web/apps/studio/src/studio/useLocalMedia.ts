"use client";

import { captureCamera, captureMicrophone } from "@allezrtc/client";
import { useEffect, useState } from "react";

import { type Source, testPattern, testTone } from "./testSource";
import { NO_MIC, type Settings, TEST_PATTERN, TEST_TONE } from "./types";

/**
 * The host's camera and microphone, recaptured when the choice or
 * orientation changes. With the camera off the device is released, so the
 * computer's camera light goes out (as in Meet); turning it on captures
 * it again.
 */
export interface LocalMedia {
  camera: MediaStreamTrack | undefined;
  mic: MediaStreamTrack | undefined;
  error: string | undefined;
}

const plain = (s: MediaStreamTrack): Source => ({ track: s, dispose: () => s.stop() });

function describe(e: unknown): string {
  if (e instanceof DOMException && e.name === "NotAllowedError") return "the browser was refused camera or microphone access";
  if (e instanceof DOMException && e.name === "NotFoundError") return "no such device";
  return e instanceof Error ? e.message : String(e);
}

export function useLocalMedia(settings: Pick<Settings, "cameraId" | "micId" | "orientation" | "name" | "cameraOff">): LocalMedia {
  const [camera, setCamera] = useState<MediaStreamTrack>();
  const [mic, setMic] = useState<MediaStreamTrack>();
  const [error, setError] = useState<string>();

  useEffect(() => {
    if (settings.cameraOff) {
      setCamera(undefined);
      return;
    }
    let source: Source | undefined;
    let cancelled = false;
    (async () => {
      try {
        const next =
          settings.cameraId === TEST_PATTERN
            ? testPattern(settings.orientation, settings.name || "Allez Studio")
            : plain(await captureCamera({ orientation: settings.orientation, ...(settings.cameraId ? { deviceId: settings.cameraId } : {}) }));
        if (cancelled) return next.dispose();
        source = next;
        setCamera(next.track);
        setError(undefined);
      } catch (e) {
        if (!cancelled) setError(`Camera: ${describe(e)}`);
      }
    })();
    return () => {
      cancelled = true;
      source?.dispose();
    };
  }, [settings.cameraId, settings.orientation, settings.name, settings.cameraOff]);

  useEffect(() => {
    if (settings.micId === NO_MIC) {
      setMic(undefined);
      return;
    }
    let source: Source | undefined;
    let cancelled = false;
    (async () => {
      try {
        const next = settings.micId === TEST_TONE ? testTone() : plain(await captureMicrophone(settings.micId ? { deviceId: settings.micId } : {}));
        if (cancelled) return next.dispose();
        source = next;
        setMic(next.track);
      } catch (e) {
        if (!cancelled) setError(`Microphone: ${describe(e)}`);
      }
    })();
    return () => {
      cancelled = true;
      source?.dispose();
    };
  }, [settings.micId]);

  return { camera, mic, error };
}
