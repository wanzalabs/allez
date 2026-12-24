// Dev check (not shipped): publish a generated portrait video and a tone.
import { Room } from "../src/index.js";

const log = (line: string) => {
  document.getElementById("log")!.textContent += `${new Date().toISOString().slice(11, 19)} ${line}\n`;
};
const params = new URLSearchParams(location.hash.slice(1));
const canvas = document.getElementById("c") as HTMLCanvasElement;
const g = canvas.getContext("2d")!;
let frame = 0;
// `#every=1500` draws a frame only every 1.5 s, as a still screen share
// sends (browsers send a screen frame only when it changes).
const every = Number(params.get("every") ?? 0);
setInterval(() => {
  frame++;
  g.fillStyle = `hsl(${(frame * 2) % 360} 60% 45%)`;
  g.fillRect(0, 0, 720, 1280);
  g.fillStyle = "white";
  g.font = "bold 120px system-ui";
  g.fillText("WEB", 230, 500);
  g.font = "bold 90px system-ui";
  g.fillText(`${(frame / 30).toFixed(1)} s`, 220, 700);
  g.fillRect(((frame * 8) % 620) + 50, 900, 100, 100);
  (video as CanvasCaptureMediaStreamTrack).requestFrame?.();
}, every || 1000 / 30);
// With `every`, a frame goes out only when drawn.
const video = canvas.captureStream(every ? 0 : 30).getVideoTracks()[0]!;
const audioCtx = new AudioContext();
const osc = audioCtx.createOscillator();
const dest = audioCtx.createMediaStreamDestination();
osc.connect(dest);
osc.start();
const audio = dest.stream.getAudioTracks()[0]!;

const room = new Room({ url: params.get("url") ?? "ws://127.0.0.1:7880/v0/ws", token: params.get("token")!, deviceId: "web-dev-page" });
room.on("state", (s) => log(`state ${s}`));
room.on("media.send_layers", (e) => log(`server: send up to ${e.max_layer} for ${e.track_id.slice(0, 8)}`));
(async () => {
  const joined = await room.connect();
  log(`joined ${joined.room.id} as ${joined.self.user_id} (${joined.self.role})`);
  // `#source=screen` publishes the canvas as a screen share (layout checks).
  const source = params.get("source") === "screen" ? "screen" : "camera";
  const cam = await room.publish(video, { source });
  log(`published camera ${cam.trackId.slice(0, 8)} (simulcast ${cam.simulcast})`);
  const mic = await room.publish(audio);
  log(`published microphone ${mic.trackId.slice(0, 8)}`);
  (window as unknown as { room: Room }).room = room;
})().catch((e: unknown) => log(`error: ${String(e)}`));
