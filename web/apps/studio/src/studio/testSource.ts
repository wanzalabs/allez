import type { Orientation } from "./types";

/** A captured source and how to release it. */
export interface Source {
  track: MediaStreamTrack;
  dispose(): void;
}

/** Colour bars with a clock: a camera for checking without one (like OBS's test source). */
export function testPattern(orientation: Orientation, label = "Allez Studio"): Source {
  const [w, h] = orientation === "portrait" ? [720, 1280] : [1280, 720];
  const canvas = document.createElement("canvas");
  canvas.width = w;
  canvas.height = h;
  const g = canvas.getContext("2d")!;
  const bars = ["#c0c0c0", "#c0c000", "#00c0c0", "#00c000", "#c000c0", "#c00000", "#0000c0"];
  const started = performance.now();
  const draw = () => {
    const bw = w / bars.length;
    bars.forEach((c, i) => {
      g.fillStyle = c;
      g.fillRect(i * bw, 0, Math.ceil(bw), h * 0.7);
    });
    g.fillStyle = "#111";
    g.fillRect(0, h * 0.7, w, h * 0.3);
    const t = (performance.now() - started) / 1000;
    g.fillStyle = "#fff";
    g.textAlign = "center";
    const unit = Math.min(w, h);
    g.font = `600 ${Math.round(unit / 18)}px system-ui`;
    g.fillText(label, w / 2, h * 0.79);
    g.font = `700 ${Math.round(unit / 10)}px ui-monospace, monospace`;
    g.fillText(new Date().toLocaleTimeString(), w / 2, h * 0.9);
    // A moving square shows motion (and frame drops).
    g.fillStyle = "#fafafa";
    g.fillRect(((t * 200) % (w - 60)) + 10, h * 0.94, 50, 30);
  };
  draw();
  const timer = setInterval(draw, 1000 / 30);
  const track = canvas.captureStream(30).getVideoTracks()[0]!;
  return {
    track,
    dispose() {
      clearInterval(timer);
      track.stop();
    },
  };
}

/**
 * Browsers start audio contexts suspended until the user interacts with
 * the page: resume on the next click or key.
 */
export function resumeOnGesture(ctx: AudioContext): void {
  if (ctx.state === "running") return;
  void ctx.resume().catch(() => undefined);
  const resume = () => {
    void ctx.resume().catch(() => undefined);
    if (ctx.state === "running" || ctx.state === "closed") {
      document.removeEventListener("pointerdown", resume);
      document.removeEventListener("keydown", resume);
    }
  };
  document.addEventListener("pointerdown", resume);
  document.addEventListener("keydown", resume);
}

/** A soft beep each second: a microphone for checking without one. */
export function testTone(): Source {
  const ctx = new AudioContext();
  resumeOnGesture(ctx);
  const osc = ctx.createOscillator();
  const gain = ctx.createGain();
  osc.frequency.value = 660;
  gain.gain.value = 0;
  osc.connect(gain);
  const out = ctx.createMediaStreamDestination();
  gain.connect(out);
  osc.start();
  const beep = () => {
    const now = ctx.currentTime;
    gain.gain.setValueAtTime(0.25, now);
    gain.gain.setValueAtTime(0, now + 0.25);
  };
  beep();
  const timer = setInterval(beep, 1000);
  const track = out.stream.getAudioTracks()[0]!;
  return {
    track,
    dispose() {
      clearInterval(timer);
      track.stop();
      void ctx.close();
    },
  };
}
