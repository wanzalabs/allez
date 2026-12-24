import { gradeHealth, type Health, type LocalTrack, type SendStats } from "@allezrtc/client";
import { useEffect, useState } from "react";

/** What the host sends, and how healthy it is. */
export interface SendHealth {
  video?: SendStats;
  audio?: SendStats;
  health: Health;
}

const NONE: SendHealth = { health: { grade: "excellent", issues: [] } };

/**
 * Measure what a camera and microphone send every `intervalMs` and grade it
 * (stream health). Undefined while nothing is
 * published.
 */
export function useSendHealth(camera: LocalTrack | undefined, mic: LocalTrack | undefined, intervalMs = 2000): SendHealth | undefined {
  const [value, setValue] = useState<SendHealth | undefined>(undefined);
  useEffect(() => {
    if (!camera && !mic) {
      setValue(undefined);
      return;
    }
    let live = true;
    const measure = async () => {
      const [video, audio] = await Promise.all([camera?.stats().catch(() => undefined), mic?.stats().catch(() => undefined)]);
      if (!live) return;
      setValue(video || audio ? { ...(video ? { video } : {}), ...(audio ? { audio } : {}), health: gradeHealth(video, audio) } : NONE);
    };
    void measure();
    const timer = setInterval(() => void measure(), intervalMs);
    return () => {
      live = false;
      clearInterval(timer);
    };
  }, [camera, mic, intervalMs]);
  return value;
}
