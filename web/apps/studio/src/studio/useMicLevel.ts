"use client";

import { useEffect, useState } from "react";

import { resumeOnGesture } from "./testSource";

/** A microphone track's input level, 0–1, updated each frame. */
export function useMicLevel(track: MediaStreamTrack | undefined): number {
  const [level, setLevel] = useState(0);
  useEffect(() => {
    if (!track) {
      setLevel(0);
      return;
    }
    const ctx = new AudioContext();
    resumeOnGesture(ctx);
    const analyser = ctx.createAnalyser();
    analyser.fftSize = 512;
    ctx.createMediaStreamSource(new MediaStream([track])).connect(analyser);
    const data = new Uint8Array(analyser.fftSize);
    let frame = 0;
    let smooth = 0;
    const tick = () => {
      analyser.getByteTimeDomainData(data);
      let peak = 0;
      for (const v of data) peak = Math.max(peak, Math.abs(v - 128));
      // Fast attack, slow release, like a broadcast meter.
      const now = Math.min(1, peak / 64);
      smooth = now > smooth ? now : smooth * 0.9;
      setLevel(smooth);
      frame = requestAnimationFrame(tick);
    };
    tick();
    return () => {
      cancelAnimationFrame(frame);
      void ctx.close();
    };
  }, [track]);
  return level;
}
