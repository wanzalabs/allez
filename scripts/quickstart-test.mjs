// Follows the web quickstart as it is printed in the docs, against a running
// `allez dev`: a host goes live, and a viewer must see moving video and hear
// sound. It needs Chrome, and uses the package from this checkout.
//
//   node scripts/quickstart-test.mjs <file with the output of `allez dev`>
import { execFileSync, spawn } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";

const root = resolve(import.meta.dirname, "..");
const log = readFileSync(process.argv[2], "utf8");
const claims = (token) => JSON.parse(Buffer.from(token.split(".")[1], "base64url"));
const tokens = Object.fromEntries((log.match(/eyJ[\w-]+\.[\w-]+\.[\w-]+/g) ?? []).map((token) => [claims(token).role, token]));
if (!tokens.host || !tokens.audience) throw new Error("no tokens in the server's output");

const CHROMES = ["/usr/bin/google-chrome", "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"];
const chromePath = process.env.CHROME ?? CHROMES.find(existsSync);
if (!chromePath) throw new Error("no Chrome found: set CHROME");

const work = mkdtempSync(join(tmpdir(), "allez-quickstart-"));
const run = (cwd, ...args) => execFileSync("pnpm", args, { cwd, stdio: ["ignore", "ignore", "inherit"] });
const sleep = (ms) => new Promise((done) => setTimeout(done, ms));
async function until(what, seconds, check) {
  for (const end = Date.now() + seconds * 1000; Date.now() < end; await sleep(250)) {
    const value = await Promise.resolve().then(check).catch(() => undefined);
    if (value) return value;
  }
  throw new Error(`${what}: not within ${seconds} s`);
}

// 1. The project, with the code from the page.
const page = readFileSync(join(root, "site/start/web.mdx"), "utf8");
const code = (file) => page.match(new RegExp("```\\w+ " + file.replace(".", "\\.") + "\\n([\\s\\S]*?)```"))[1];
const app = join(work, "my-live");
mkdirSync(app);
for (const file of ["index.html", "main.ts"]) writeFileSync(join(app, file), code(file));
run(join(root, "web/packages/client"), "pack", "--pack-destination", work);
run(app, "init");
run(app, "add", join(work, readdirSync(work).find((file) => file.endsWith(".tgz"))));
run(app, "add", "-D", "vite", "typescript");

const vite = spawn(join(app, "node_modules/.bin/vite"), ["--port", "5188", "--strictPort"], { cwd: app, stdio: "ignore" });
const chrome = spawn(chromePath, [
  "--remote-debugging-port=9344", `--user-data-dir=${join(work, "chrome")}`, "--no-first-run", "--no-default-browser-check",
  "--use-fake-device-for-media-stream", "--use-fake-ui-for-media-stream", "--mute-audio",
  // Two tabs share a window: the hidden one must keep going.
  "--disable-renderer-backgrounding", "--disable-backgrounding-occluded-windows",
  ...(process.env.CI ? ["--headless=new", "--no-sandbox"] : []),
  "about:blank",
], { stdio: "ignore" });

// Keeps every connection of the page, to say how far it came if the test fails.
const KEEP = `const Real = RTCPeerConnection; window.connections = [];
  window.RTCPeerConnection = class extends Real { constructor(...args) { super(...args); connections.push(this); } };`;
const DESCRIBE = `(async () => {
  const lines = [];
  for (const connection of connections) {
    lines.push("connection: " + connection.connectionState);
    for (const s of (await connection.getStats()).values()) {
      if (s.type.endsWith("-candidate")) lines.push("  " + s.type + " " + s.protocol + " " + s.address + ":" + s.port);
      if (s.type === "candidate-pair") lines.push("  pair " + s.state + ", sent " + s.bytesSent + ", received " + s.bytesReceived + ", checks " + s.requestsSent + ", answers " + s.responsesReceived);
    }
  }
  return lines.join("\\n");
})()`;

/** One tab, driven over the DevTools protocol. */
async function tab() {
  const target = await (await fetch("http://127.0.0.1:9344/json/new?about:blank", { method: "PUT" })).json();
  const socket = new WebSocket(target.webSocketDebuggerUrl);
  await new Promise((open, fail) => Object.assign(socket, { onopen: open, onerror: fail }));
  const waiting = new Map();
  let last = 0;
  socket.onmessage = ({ data }) => {
    const { id, result } = JSON.parse(data);
    waiting.get(id)?.(result);
  };
  const send = (method, params = {}) => new Promise((done) => {
    waiting.set(++last, done);
    socket.send(JSON.stringify({ id: last, method, params }));
  });
  const evaluate = async (expression) => (await send("Runtime.evaluate", { expression, returnByValue: true, awaitPromise: true })).result?.value;
  return { send, evaluate };
}

async function joinRoom(name, token) {
  const it = await tab();
  tabs.set(name, it);
  await it.send("Page.enable");
  await it.send("Page.addScriptToEvaluateOnNewDocument", { source: KEEP });
  await it.send("Page.navigate", { url: "http://localhost:5188/" });
  await until(`${name}'s page`, 20, () => it.evaluate("document.readyState === 'complete' && !!document.querySelector('#join button')"));
  await sleep(500);
  await it.evaluate(`document.querySelector("#token").value = ${JSON.stringify(token)}`);
  // A real click: browsers block sound on a page that nobody touched.
  const [x, y] = await it.evaluate("(({ x, y, width, height }) => [x + width / 2, y + height / 2])(document.querySelector('#join button').getBoundingClientRect())");
  for (const type of ["mousePressed", "mouseReleased"]) await it.send("Input.dispatchMouseEvent", { type, x, y, button: "left", clickCount: 1 });
  await until(`${name} connects`, 20, async () => (await it.evaluate("document.querySelector('#status').textContent")) === "connected");
  console.log(`${name}: connected`);
  return it;
}

const tabs = new Map();
let failed;
try {
  await until("the page's server", 30, () => fetch("http://localhost:5188/").then((r) => r.ok));
  await until("Chrome", 20, () => fetch("http://127.0.0.1:9344/json/version").then((r) => r.ok));
  await joinRoom("host", tokens.host);
  const viewer = await joinRoom("viewer", tokens.audience);
  const look = () => viewer.evaluate(`(() => {
    const at = (kind) => document.querySelector("#stage " + kind);
    const [video, audio] = [at("video"), at("audio")];
    return video?.videoWidth && !video.paused && !audio?.paused ? { width: video.videoWidth, height: video.videoHeight, video: video.currentTime, audio: audio.currentTime } : undefined;
  })()`);
  const first = await until("the viewer sees video", 30, look);
  await until("the video and sound move on", 15, async () => {
    const now = await look();
    return now && now.video > first.video + 2 && now.audio > first.audio + 2;
  });
  console.log(`viewer: sees ${first.width}x${first.height} video, and hears sound`);
} catch (error) {
  failed = error;
  for (const [name, it] of tabs) console.error(`${name}\n${await it.evaluate(DESCRIBE)}`);
} finally {
  chrome.kill();
  vite.kill();
}
if (failed) {
  console.error(`FAILED: ${failed.message}`);
  process.exit(1);
}
