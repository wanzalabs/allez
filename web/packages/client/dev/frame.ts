// Dev check (not shipped): does `atFrame` pick the sample of the frame on
// screen? The sender draws a counter into each frame as black and white
// blocks and sends the same counter as data. The viewer, whose video is
// held back by `#delay=` ms, reads the counter from the picture.
import { Room } from "../src/index.js";

const params = new URLSearchParams(location.hash.slice(1));
const url = params.get("url") ?? "ws://127.0.0.1:7880/v0/ws";
const delay = Number(params.get("delay") ?? 1000);
const BITS = 12;
const log = (line: string) => (document.getElementById("log")!.textContent += `${line}\n`);

const canvas = document.getElementById("c") as HTMLCanvasElement;
const g = canvas.getContext("2d")!;
const cell = canvas.width / BITS;
let n = 0;
let mic: string | undefined;
function draw(): void {
  for (let i = 0; i < BITS; i++) {
    g.fillStyle = (n >> i) & 1 ? "#fff" : "#000";
    g.fillRect(i * cell, 0, cell + 1, canvas.height);
  }
}
const probe = document.createElement("canvas");
probe.width = BITS;
probe.height = 1;
const p = probe.getContext("2d", { willReadFrequently: true })!;
function read(v: HTMLVideoElement): number {
  p.drawImage(v, 0, v.videoHeight * 0.4, v.videoWidth, v.videoHeight * 0.2, 0, 0, BITS, 1);
  const px = p.getImageData(0, 0, BITS, 1).data;
  let out = 0;
  for (let i = 0; i < BITS; i++) if (px[i * 4]! > 128) out |= 1 << i;
  return out;
}

// Server time each counter was drawn and sent.
const sent: Record<number, number> = {};
(window as unknown as { sent: typeof sent }).sent = sent;
const readings: { shown: number; frame: number | undefined; latest: number | undefined }[] = [];
(window as unknown as { readings: typeof readings }).readings = readings;
(async () => {
  draw();
  const host = new Room({ url, token: params.get("host")!, deviceId: "frame-host", autoSubscribe: false });
  await host.connect();
  const cam = await host.publish(canvas.captureStream(30).getVideoTracks()[0]!, { source: "camera" });
  // `#sound=1`: browsers report exact frame times only with sound beside the video.
  if (params.get("sound")) {
    const audio = new AudioContext();
    const tone = audio.createOscillator();
    const to = audio.createMediaStreamDestination();
    tone.connect(to);
    tone.start();
    log(`sound: ${audio.state}`);
    mic = (await host.publish(to.stream.getAudioTracks()[0]!)).trackId;
  }
  const out = await host.data.publish("hr");
  setInterval(() => {
    n = (n + 1) % (1 << BITS);
    draw();
    sent[n] = host.data.port.clock.nowMs();
    void out.send(n);
  }, 100);

  const viewer = new Room({ url, token: params.get("viewer")!, deviceId: "frame-viewer", autoSubscribe: false });
  await viewer.connect();
  viewer.data.subscribe("hr", () => undefined);
  const track = await viewer.subscribe(cam.trackId);
  const v = document.getElementById("v") as HTMLVideoElement;
  track.attach(v);
  if (mic) (await viewer.subscribe(mic)).attach(Object.assign(document.createElement("audio"), { autoplay: true, muted: true }));
  // Hold the video back, as a bad network does.
  const session = (viewer as unknown as { media: { current: { consumers: Map<string, { rtpReceiver: RTCRtpReceiver & { jitterBufferTarget?: number } }> } } }).media.current;
  for (const c of session.consumers.values()) c.rtpReceiver.jitterBufferTarget = delay;
  log(`delay asked: ${delay} ms`);
  // For looking closer: the raw playout report, and the SDK's estimate.
  (window as unknown as { probe: () => Promise<unknown> }).probe = async () => {
    const c = [...session.consumers.values()][0]!.rtpReceiver;
    const row: Record<string, unknown> = { serverNow: viewer.data.port.clock.nowMs(), offset: viewer.data.port.clock.offset };
    (await c.getStats()).forEach((s: Record<string, unknown>) => {
      if (s.type === "inbound-rtp") for (const k of ["estimatedPlayoutTimestamp", "jitterBufferDelay", "jitterBufferEmittedCount", "jitterBufferTargetDelay", "timestamp"]) row[k] = s[k];
      if (s.type === "remote-outbound-rtp") row.senderReport = [s.remoteTimestamp, s.timestamp];
    });
    row.sync = c.getSynchronizationSources();
    return row;
  };
  setInterval(async () => {
    if (!v.videoWidth) return;
    const picked = await viewer.data.atFrame("hr", track.trackId);
    const me = host.self!.user_id;
    readings.push({ shown: read(v), frame: picked.get(me)?.payload as number, latest: viewer.data.latest("hr").get(me)?.payload as number });
  }, 370);
})().catch((e: unknown) => log(`error: ${String(e)}`));
