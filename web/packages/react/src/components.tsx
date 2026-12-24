import { type LocalTrack, type RemoteTrack, setSpeaker } from "@allezrtc/client";
import { type CSSProperties, useEffect, useRef, type VideoHTMLAttributes } from "react";

import { useRemoteTracks } from "./hooks.js";

/** How to fit the video into its box. */
export type VideoFit = "cover" | "contain";

export interface VideoTrackProps extends Omit<VideoHTMLAttributes<HTMLVideoElement>, "ref"> {
  track: LocalTrack | RemoteTrack | undefined;
  /** `cover` fills the box (crops), `contain` shows it all (bars). Default `cover`. */
  fit?: VideoFit;
  /** Mirror it (your own front camera usually is). */
  mirror?: boolean;
}

function isRemote(t: LocalTrack | RemoteTrack): t is RemoteTrack {
  return "owner" in t;
}

/**
 * Play a video track. A remote one reports this element's visibility and
 * size, so a hidden or small tile costs less (see `RemoteTrack.attach`).
 */
export function VideoTrack({ track, fit = "cover", mirror = false, style, ...rest }: VideoTrackProps) {
  const ref = useRef<HTMLVideoElement>(null);
  useEffect(() => {
    const el = ref.current;
    if (!el || !track) return;
    if (isRemote(track)) return track.attach(el);
    const show = () => {
      el.srcObject = new MediaStream([track.mediaTrack]);
    };
    show();
    // A device switch replaces the browser track.
    const off = track.on("media", show);
    return () => {
      off();
      el.srcObject = null;
    };
  }, [track]);
  const css: CSSProperties = { objectFit: fit, ...(mirror ? { transform: "scaleX(-1)" } : {}), ...style };
  return <video ref={ref} autoPlay playsInline muted style={css} {...rest} />;
}

export interface AudioTrackProps {
  track: RemoteTrack;
  /** Speaker (audio output device id), where the browser can choose. */
  speaker?: string;
  /** 0–1. */
  volume?: number;
}

/** Play a remote audio track (renders nothing visible). */
export function AudioTrack({ track, speaker, volume }: AudioTrackProps) {
  const ref = useRef<HTMLAudioElement>(null);
  useEffect(() => {
    const el = ref.current;
    return el ? track.attach(el) : undefined;
  }, [track]);
  useEffect(() => {
    if (ref.current && speaker) void setSpeaker(ref.current, speaker).catch(() => undefined);
  }, [speaker]);
  useEffect(() => {
    if (ref.current && volume !== undefined) ref.current.volume = volume;
  }, [volume]);
  return <audio ref={ref} autoPlay />;
}

/** Play everyone's audio: put one in the room's tree. */
export function RoomAudio({ speaker, volume }: { speaker?: string; volume?: number }) {
  const tracks = useRemoteTracks().filter((t) => t.kind === "audio");
  return (
    <>
      {tracks.map((t) => (
        <AudioTrack key={t.trackId} track={t} {...(speaker ? { speaker } : {})} {...(volume === undefined ? {} : { volume })} />
      ))}
    </>
  );
}
