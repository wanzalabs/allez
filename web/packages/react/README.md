# @allezrtc/react

React hooks and components for [`@allezrtc/client`](../client).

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

License: [Apache 2.0](LICENSE).
