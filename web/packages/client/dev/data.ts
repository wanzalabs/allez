// Dev check (not shipped): data topics over DataChannels.
import { type DataSample, Room } from "../src/index.js";

const log = (line: string) => {
  document.getElementById("log")!.textContent += `${new Date().toISOString().slice(11, 19)} ${line}\n`;
};
const params = new URLSearchParams(location.hash.slice(1));
const room = new Room({ url: "ws://127.0.0.1:7880/v0/ws", token: params.get("token")!, deviceId: "web-data-page", autoSubscribe: false });
const got: DataSample[] = [];
(async () => {
  await room.connect();
  (window as unknown as { room: Room }).room = room;
  log(`joined ${room.room?.id}`);
  room.data.subscribe("hr", (s) => got.push(s));
  const hr = await room.data.publish("hr");
  log(`publishing hr over a DataChannel: ${hr.overChannel}`);
  let bpm = 100;
  setInterval(() => void hr.send({ bpm: bpm++ }), 500);
  setInterval(() => {
    const by: Record<string, number> = {};
    for (const s of got.splice(0)) by[s.from] = (by[s.from] ?? 0) + 1;
    log(`hr in 2 s: ${JSON.stringify(by)} | top: ${JSON.stringify(room.data.aggregates("hr")["topN:bpm:3"])} | over channel: ${hr.overChannel}`);
  }, 2000);
})().catch((e: unknown) => log(`error: ${String(e)}`));
