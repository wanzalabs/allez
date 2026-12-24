// Dev check (not shipped): a tiny viewer built on the hooks.
import { createRoot } from "react-dom/client";
import { useState } from "react";

import { RoomAudio, RoomProvider, useChat, useConnect, useConnectionState, useIsSpeaking, useParticipants, useRemoteTracks, useSharedState, useTrackState, VideoTrack } from "../src/index.js";
import type { RemoteTrack } from "@allezrtc/client";

const token = new URLSearchParams(location.hash.slice(1)).get("token")!;

function Tile({ track }: { track: RemoteTrack }) {
  const speaking = useIsSpeaking(track.owner);
  const { layer, orientation } = useTrackState(track);
  return (
    <figure>
      <VideoTrack track={track} className={speaking ? "speaking" : ""} />
      <figcaption data-testid={`tile-${track.owner}`}>{track.owner} · {orientation} · {layer ?? "-"}</figcaption>
    </figure>
  );
}

function Viewer() {
  const state = useConnectionState();
  const people = useParticipants();
  const video = useRemoteTracks().filter((t) => t.kind === "video");
  const { messages, chat } = useChat();
  const { entry } = useSharedState("tick");
  const [draft, setDraft] = useState("");
  return (
    <div>
      <p id="status">{state} · {people.length} here · tick {String(entry?.value ?? "-")}</p>
      <div className="tiles">{video.map((t) => <Tile key={t.trackId} track={t} />)}</div>
      <RoomAudio />
      <ul id="chat">{messages.slice(-5).map((m) => <li key={m.message_id}>{m.from}: {m.text}</li>)}</ul>
      <form onSubmit={(e) => { e.preventDefault(); void chat.send(draft); setDraft(""); }}>
        <input id="draft" value={draft} onChange={(e) => setDraft(e.target.value)} />
        <button>Send</button>
      </form>
    </div>
  );
}

function App() {
  const { room, error } = useConnect({ url: "ws://127.0.0.1:7880/v0/ws", token, deviceId: "web-react-dev" });
  if (error) return <p>error: {error.message}</p>;
  return room ? <RoomProvider room={room}><Viewer /></RoomProvider> : null;
}

createRoot(document.getElementById("root")!).render(<App />);
