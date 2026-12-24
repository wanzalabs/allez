# Allez

**Live video, audio and data for your app, on a server you run.**

Allez is an open-source server for live rooms, with SDKs for the web, React and Flutter. Build a live show, a class, a call between a few people, or anything where people need to see each other and share data as it happens.

> [!WARNING]
> Allez is early software. The protocol is version 0, so an update may need the server and the SDKs to change together. The packages aren't on npm or pub.dev yet.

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

You need Rust 1.85 or newer, Python 3.10 or newer, and a C++ compiler. The first build compiles the media engine, so it takes a while.

```bash
git clone https://github.com/wanzalabs/allez.git
cd allez/server
cargo build --release -p allez-server
./target/release/allez dev
```

`allez dev` needs no settings. It prints the addresses to connect to, and tokens for a host, a co-host and a viewer.

Then join from a web page:

```ts
import { Room } from "@allez/client";

const room = new Room({ url: "ws://localhost:7880/v0/ws", token: "A TOKEN FROM THE SERVER" });
room.on("track", (track) => {
  if (track.kind === "video") track.attach(document.querySelector("video")!);
});
await room.connect();
```

Step by step, in the docs: [Web](site/start/web.mdx) · [React](site/start/react.mdx) · [Flutter](site/start/flutter.mdx)

## SDKs

| | Package | Runs on |
|---|---|---|
| **Web** | [`@allez/client`](web/packages/client) | Browsers |
| **React** | [`@allez/react`](web/packages/react) | Browsers |
| **Flutter** | [`allez`](sdk) | Android and iOS |

To build one for another platform, start with the [protocol](site/reference/protocol.mdx).

## Example app

[`examples/class`](examples/class) is a complete live fitness class in Flutter, with its backend. It is made to be read and copied from.

## Documentation

The docs are in [`site/`](site). To read them in a browser:

```bash
cd site
npx mint dev
```

| | |
|---|---|
| [Core ideas](site/start/core-ideas.mdx) | Rooms, roles, tracks and tokens |
| [Run a server](site/start/run-a-server.mdx) | On your own machine |
| [Production](site/hosting/production.mdx) | On a server for real people |
| [Server API](site/reference/server-api.mdx) | Control rooms from your backend |
| [Server settings](site/reference/server-settings.mdx) | Every environment variable |

## What's in this repository

| Folder | |
|---|---|
| [`server/`](server) | The server, in Rust |
| [`web/`](web) | The web and React SDKs, and the [Studio](web/apps/studio) |
| [`sdk/`](sdk) | The Flutter SDK |
| [`protocol/`](protocol) | The messages between the server and the SDKs, and the code generator |
| [`examples/`](examples) | Example apps |
| [`site/`](site) | The documentation |

## Contributing

Bug reports, ideas and pull requests are welcome. [CONTRIBUTING.md](CONTRIBUTING.md) has the setup and the checks to run.

Found a security problem? Please report it privately, as [SECURITY.md](SECURITY.md) explains.

## License

[Apache 2.0](LICENSE)
