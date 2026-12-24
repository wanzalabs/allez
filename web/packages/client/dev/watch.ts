// Dev check (not shipped): watch everyone in the room.
import { type RemoteTrack, Room } from "../src/index.js";

const log = (line: string) => {
  document.getElementById("log")!.textContent += `${new Date().toISOString().slice(11, 19)} ${line}\n`;
};
const params = new URLSearchParams(location.hash.slice(1));
const tiles = document.getElementById("tiles")!;
const videos: HTMLVideoElement[] = [];
const size = (w: string) => videos.forEach((v) => (v.style.width = w));
document.getElementById("small")!.onclick = () => size("160px");
document.getElementById("large")!.onclick = () => size("640px");
document.getElementById("hide")!.onclick = () => videos.forEach((v) => (v.style.display = "none"));
document.getElementById("show")!.onclick = () => videos.forEach((v) => (v.style.display = ""));

const room = new Room({ url: params.get("url") ?? "ws://127.0.0.1:7880/v0/ws", token: params.get("token")!, deviceId: "web-dev-watch" });
room.on("state", (s) => log(`state ${s}`));
room.on("track", (t: RemoteTrack) => {
  log(`receiving ${t.owner}/${t.source} (${t.kind}${t.orientation ? `, ${t.orientation}` : ""})`);
  const el = document.createElement(t.kind === "video" ? "video" : "audio");
  el.autoplay = true;
  el.muted = true;
  (el as HTMLVideoElement).playsInline = true;
  if (t.kind === "video") {
    videos.push(el as HTMLVideoElement);
    tiles.append(el);
  }
  t.attach(el);
  t.on("layer", (l) => log(`${t.owner}/${t.source}: layer ${l}`));
  t.on("ended", () => {
    log(`${t.owner}/${t.source} ended`);
    el.remove();
  });
});
setInterval(() => {
  for (const v of videos) if (v.videoWidth) v.title = `${v.videoWidth}x${v.videoHeight}`;
  (window as unknown as { sizes: string[] }).sizes = videos.map((v) => `${v.videoWidth}x${v.videoHeight}`);
}, 500);
(async () => {
  const joined = await room.connect();
  log(`joined ${joined.room.id} as ${joined.self.user_id}; ${room.tracks.size} tracks`);
  (window as unknown as { room: Room }).room = room;
})().catch((e: unknown) => log(`error: ${String(e)}`));
