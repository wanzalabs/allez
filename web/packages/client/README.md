# @allezrtc/client

Allez for the browser: rooms, live video and sound, chat, shared state and data topics.

```ts
import { Room } from "@allezrtc/client";

const room = new Room({
  url: "wss://rtc.example.com/v0/ws",
  // Minted by your backend with your API secret; never in the browser.
  token: () => fetch("/api/live-token").then((r) => r.text()),
});
room.on("participants", (people) => console.log([...people.keys()]));
room.on("track", (track) => track.kind === "video" && track.attach(document.querySelector("video")!));
await room.connect();
await room.chat.send("hi");
```

- **[Quickstart](https://allez.wanzalabs.com/start/web):** a host and a viewer in a room, step by step.
- **[Reference](https://allez.wanzalabs.com/reference/web):** everything the package has.
- **[Run a server](https://allez.wanzalabs.com/start/run-a-server):** the package connects to an Allez server, which you run yourself.

License: [Apache 2.0](LICENSE).
