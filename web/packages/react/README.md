# @allezrtc/react

React hooks and components for [`@allezrtc/client`](https://www.npmjs.com/package/@allezrtc/client).

```tsx
import { RoomAudio, RoomProvider, useConnect, useRemoteTracks, VideoTrack } from "@allezrtc/react";

function Stage() {
  const video = useRemoteTracks().filter((t) => t.kind === "video");
  return (
    <>
      {video.map((t) => <VideoTrack key={t.trackId} track={t} />)}
      <RoomAudio />
    </>
  );
}

export function Live({ token }: { token: string }) {
  const { room, error } = useConnect({ url: "wss://rtc.example.com/v0/ws", token });
  if (error) return <p>{error.message}</p>;
  return room ? <RoomProvider room={room}><Stage /></RoomProvider> : null;
}
```

- **Room:** `useConnect`, `RoomProvider`, `useRoom`, `useConnectionState`, `useSelf`.
- **People and tracks:** `useParticipants`, `useParticipant`, `useTracks`, `useLocalTracks`, `useRemoteTracks`, `useTrackState`.
- **Room features:** `useSpeakers`, `useIsSpeaking`, `useCounts`, `useChat`, `useSharedState`, `useInvites`.
- **Data:** `useDataLatest`, `useDataAggregates`.
- **Devices:** `useDevices`.
- **Components:** `<VideoTrack>` (a remote video reports its visibility and size, which picks the quality), `<AudioTrack>`, `<RoomAudio>`.
- **Anything else:** `useEmitterValue(emitter, events, read)` for any room or track event.

**Docs:** [Quickstart](https://allez.wanzalabs.com/start/react) · [Reference](https://allez.wanzalabs.com/reference/react) · [Run a server](https://allez.wanzalabs.com/start/run-a-server)

License: [Apache 2.0](LICENSE).
