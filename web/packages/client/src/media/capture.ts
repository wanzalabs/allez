/** Devices and captures in the browser. */

/** Microphones, cameras and speakers, as the browser lists them (names need a granted permission). */
export interface DeviceList {
  microphones: MediaDeviceInfo[];
  cameras: MediaDeviceInfo[];
  speakers: MediaDeviceInfo[];
}

/** List the devices. */
export async function listDevices(): Promise<DeviceList> {
  const all = await navigator.mediaDevices.enumerateDevices();
  return {
    microphones: all.filter((d) => d.kind === "audioinput"),
    cameras: all.filter((d) => d.kind === "videoinput"),
    speakers: all.filter((d) => d.kind === "audiooutput"),
  };
}

/** How to capture a camera. */
export interface CameraOptions {
  deviceId?: string;
  /** `user` (front) or `environment` (back) on phones. */
  facingMode?: "user" | "environment";
  /** Portrait (720×1280) or landscape (1280×720, the default). */
  orientation?: "portrait" | "landscape";
  frameRate?: number;
}

/** Capture a camera at 720p, portrait or landscape. */
export async function captureCamera(options: CameraOptions = {}): Promise<MediaStreamTrack> {
  const portrait = options.orientation === "portrait";
  const stream = await navigator.mediaDevices.getUserMedia({
    video: {
      ...(options.deviceId ? { deviceId: { exact: options.deviceId } } : {}),
      ...(options.facingMode ? { facingMode: options.facingMode } : {}),
      width: { ideal: portrait ? 720 : 1280 },
      height: { ideal: portrait ? 1280 : 720 },
      // A landscape webcam gives portrait by cropping (Chrome, Safari).
      aspectRatio: { ideal: portrait ? 9 / 16 : 16 / 9 },
      resizeMode: "crop-and-scale",
      frameRate: { ideal: options.frameRate ?? 30 },
    } as MediaTrackConstraints,
  });
  return stream.getVideoTracks()[0]!;
}

/** Capture a microphone, with echo cancellation and noise suppression on. */
export async function captureMicrophone(options: { deviceId?: string } = {}): Promise<MediaStreamTrack> {
  const stream = await navigator.mediaDevices.getUserMedia({
    audio: { ...(options.deviceId ? { deviceId: { exact: options.deviceId } } : {}), echoCancellation: true, noiseSuppression: true, autoGainControl: true },
  });
  return stream.getAudioTracks()[0]!;
}

/** Capture a screen, window or tab (the browser asks which). With `audio`, the browser may include tab or system sound. */
export async function captureScreen(options: { audio?: boolean } = {}): Promise<{ video: MediaStreamTrack; audio?: MediaStreamTrack }> {
  const stream = await navigator.mediaDevices.getDisplayMedia({ video: { frameRate: { ideal: 15 } }, audio: options.audio ?? false });
  const audio = stream.getAudioTracks()[0];
  return { video: stream.getVideoTracks()[0]!, ...(audio ? { audio } : {}) };
}

/** Whether this browser can choose a speaker for an element (`setSinkId`). */
export function canChooseSpeaker(): boolean {
  return typeof HTMLMediaElement !== "undefined" && "setSinkId" in HTMLMediaElement.prototype;
}

/** Play `element`'s audio on speaker `deviceId`. Resolves `false` where the browser can't (Safari). */
export async function setSpeaker(element: HTMLMediaElement, deviceId: string): Promise<boolean> {
  const el = element as HTMLMediaElement & { setSinkId?: (id: string) => Promise<void> };
  if (!el.setSinkId) return false;
  await el.setSinkId(deviceId);
  return true;
}
