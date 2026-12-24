import type { Project } from "@/lib/session";

/** A camera choice: a device id, or the built-in test pattern. */
export const TEST_PATTERN = "test-pattern";
/** A microphone choice: a device id, the test tone, or none. */
export const TEST_TONE = "test-tone";
export const NO_MIC = "none";

export type Orientation = "portrait" | "landscape";

/** Who a recording shows: everyone publishing, or just the host using this Studio. */
export type RecordScope = "everyone" | "host";

/** A recording made in this live. */
export interface Recording {
  id: string;
  scope: RecordScope;
}

/** What the host picked in setup (and can change live). */
export interface Settings {
  name: string;
  room: string;
  orientation: Orientation;
  /** Device id, `TEST_PATTERN`, or "" for the default camera. */
  cameraId: string;
  /** Device id, `TEST_TONE`, `NO_MIC`, or "" for the default microphone. */
  micId: string;
  /** Audio output device id ("" for the default). */
  speakerId: string;
  /** Start with the camera or mic switched off (the toggles under the preview). */
  cameraOff?: boolean;
  micOff?: boolean;
}

/** The console project this Studio is open in, if it's a console's. */
export interface Workspace {
  project: Project;
  userName: string;
  /** Back to the project. */
  consoleUrl: string;
}

/** How the session went (the end screen). */
export interface Summary {
  room: string;
  startedAt: number | undefined;
  endedAt: number;
  peakViewers: number;
  messages: number;
  ended: "ended" | "left" | "lost";
  /** This live's recordings, oldest first. */
  recordings: Recording[];
  /** The last of them was still going. */
  recording: boolean;
}
