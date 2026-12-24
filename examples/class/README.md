# Live class

A live fitness class: the coach is on everyone's screen, and sees every member who trains. It is a complete small app, made to be read and copied from.

| Folder | What |
|---|---|
| `app/` | The Flutter app for coaches and members, on Android and iOS |
| `server/` | Its backend: sign-in, the list of classes, and tokens. Node, without dependencies |

## What it shows

| In the app | How it is built | Where |
|---|---|---|
| Members train on camera, or only watch | They join as `audience` and become a `cohost`; the coach is the `host` | `session/class_session.dart` |
| See yourself before you join | `LivePreview`, then `room.local.publishPreview` | `session/preview.dart`, `screens/join_sheet.dart` |
| The coach's count changes with the video | A data topic, read for the frame on screen with `room.data.atFrame` | `session/class_session.dart` |
| Each member's reps on their tile | A data topic that each member publishes | `ui/reps.dart` |
| One rest timer on every phone | Shared state, and the server's clock | `session/workout.dart` |
| Chat with replies and an unread count | `room.chat` | `ui/chat.dart` |
| Mute, mute all, invite to go on camera, remove | `room.moderation` and `room.cohost` | `session/coach_actions.dart` |
| Whoever a host spotlights in the Studio, or the screen they share, is large on every phone | The room's scene, in the app's own layout | `session/stage.dart` |
| Reconnecting, removed, class over | Room events | `screens/class_screen.dart` |

The roles and what each may do are decided in `server/live.ts`, never in the app.

## Run it

**1. The live server.** Start it with Docker, as in [Run a server](../../site/start/run-a-server.mdx).

**2. The backend.** It needs Node 22.18 or newer, and the live server's secret. In `examples/class/server`:

```bash
ALLEZ_TOKEN_SECRET=$(docker exec allez cat /data/dev-secret) npm start
```

If you built the server yourself, the secret is in `~/.allez/dev-secret`.

**3. The app.** In `examples/class/app`:

| Where it runs | Command |
|---|---|
| Android emulator, iOS simulator | `flutter run` |
| A phone on the same Wi-Fi | `flutter run --release --dart-define=BACKEND_URL=http://<your computer's address>:8080` |

Sign in on one device as a coach and start a class, then sign in on another as a member. The iOS simulator has no camera: use it to watch.

## Settings of the backend

| Variable | Default | |
|---|---|---|
| `ALLEZ_TOKEN_SECRET` | required | The live server's token secret |
| `ALLEZ_TOKEN_KEY_ID` | none | The key's id, when the server has several projects. The secret is then that key's |
| `ALLEZ_API_URL` | `http://127.0.0.1:7880` | Where the backend reaches the live server |
| `ALLEZ_PUBLIC_URL` | port 7880 on the host the app called | Where the app reaches the live server |
| `PORT` | `8080` | |

## Before you use it for real

- The sign-in believes everybody. Use your own.
- The backend keeps everything in memory: a restart signs everyone out.
- The app allows `http` and `ws`, so it can talk to your computer. Use `https` and `wss`, and remove `usesCleartextTraffic` from the Android manifest.

## Tests

```bash
(cd server && npm test)
(cd app && flutter test)
```

The app's tests use the SDK's fake server, so they need nothing running.

The font is [Inter](https://github.com/rsms/inter), under the [SIL Open Font License](app/assets/fonts/OFL.txt).
