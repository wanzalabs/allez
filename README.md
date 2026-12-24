# Allez

**Live video, audio and data for your app, on a server you run.**

Allez is an open-source server for live rooms, with SDKs for the web, React and Flutter. Build a live show, a class, a call between a few people, or anything where people need to see each other and share data as it happens.

> [!WARNING]
> Allez is early software. Until version 1.0, an update may need the server and the SDKs to change together.

## Features

- **Video and audio:** camera, microphone and screen sharing. Each viewer gets the quality that fits their screen and network.
- **Your own data:** send scores, sensor readings or positions many times a second, matched to the picture on screen.
- **Roles:** hosts, co-hosts and an audience, with invitations and moderation. The server checks every action.
- **Chat and shared state:** messages, and values that stay the same for everyone in the room.
- **Recording:** a whole room or single tracks, saved to your own S3-compatible storage.
- **Streaming out:** RTMP to YouTube, Twitch, Facebook and others, or HLS for large audiences.
- **Server API and webhooks:** control rooms from your backend, and hear what happens in them.
- **Bad networks:** people come back to the room after a dropped connection, and the sound goes on when there is no bandwidth for video.
- **Studio:** a web app to go live from a browser, ready to host yourself.

## Quick start

Start the server with Docker. Put your computer's address on the network in place of `192.168.1.5`:

```bash
docker run --rm --name allez -v allez:/data \
  -p 7880:7880 -p 40000-40001:40000-40001/udp \
  ghcr.io/wanzalabs/allez dev --announce 192.168.1.5
```

It needs no other settings. It prints the addresses to connect to, and tokens for a host, a co-host and a viewer.

Then join from a web page, with `npm install @allezrtc/client`:

```ts
import { Room } from "@allezrtc/client";

const room = new Room({ url: "ws://localhost:7880/v0/ws", token: "A TOKEN FROM THE SERVER" });
room.on("track", (track) => {
  if (track.kind === "video") track.attach(document.querySelector("video")!);
});
await room.connect();
```

Step by step, in the docs: [Web](https://allez.wanzalabs.com/start/web) · [React](https://allez.wanzalabs.com/start/react) · [Flutter](https://allez.wanzalabs.com/start/flutter)

## SDKs

| | Package | Runs on |
|---|---|---|
| **Web** | [`@allezrtc/client`](web/packages/client) | Browsers |
| **React** | [`@allezrtc/react`](web/packages/react) | Browsers |
| **Flutter** | [`allez`](sdk) | Android and iOS |

To build one for another platform, start with the [protocol](https://allez.wanzalabs.com/reference/protocol).

## Example app

[`examples/class`](examples/class) is a complete live fitness class in Flutter, with its backend. It is made to be read and copied from.

## Documentation

Everything is at **[allez.wanzalabs.com](https://allez.wanzalabs.com)**. Good places to start:

| | |
|---|---|
| [Core ideas](https://allez.wanzalabs.com/start/core-ideas) | Rooms, roles, tracks and tokens |
| [Run a server](https://allez.wanzalabs.com/start/run-a-server) | With Docker, or built from source |
| [Production](https://allez.wanzalabs.com/hosting/production) | On a server for real people |
| [Server API](https://allez.wanzalabs.com/reference/server-api) | Control rooms from your backend |
| [Server settings](https://allez.wanzalabs.com/reference/server-settings) | Every environment variable |

## What's in this repository

| Folder | |
|---|---|
| [`server/`](server) | The server, in Rust |
| [`web/`](web) | The web and React SDKs, and the [Studio](web/apps/studio) |
| [`sdk/`](sdk) | The Flutter SDK |
| [`protocol/`](protocol) | The messages between the server and the SDKs, and the code generator |
| [`examples/`](examples) | Example apps |
| [`site/`](site) | The documentation. To see your changes: `cd site && npx mint dev` |

## Contributing

Bug reports, ideas and pull requests are welcome. [CONTRIBUTING.md](CONTRIBUTING.md) has the setup and the checks to run.

Found a security problem? Please report it privately, as [SECURITY.md](SECURITY.md) explains.

## License

[Apache 2.0](LICENSE)
