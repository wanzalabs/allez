# Allez Studio

Go live from the browser: set up, wait in the green room, go live, see how it went. Self-hosted, with one admin login.

## Run it

```bash
cp .env.example .env.local   # fill it in
pnpm --filter @allezrtc/studio dev   # http://localhost:3100
```

| Variable | What |
|---|---|
| `ALLEZ_URL` | The server's WebSocket URL, as browsers reach it |
| `ALLEZ_TOKEN_SECRET` | The server's token secret: Studio mints host tokens with it |
| `STUDIO_PASSWORD` | The admin password |
| `STUDIO_SESSION_SECRET` | 32+ random characters; signs the login cookie |
| `STUDIO_HOST_ID` | The host's user id in rooms (default `studio`) |
| `ALLEZ_API_URL` | The server's HTTP API, for recording and restreaming (default: `ALLEZ_URL`'s origin) |
| `ALLEZ_API_SECRET` | The server's API secret (not needed under `allez dev`) |

**Beside a console of your own,** the Studio has no password and no project's secrets: people sign in at the console and open it for one project, at `/p/<project>`. Set these instead:

| Variable | What |
|---|---|
| `STUDIO_CONSOLE_URL` | The console |
| `STUDIO_CONSOLE_SECRET` | The secret the two share, 32+ characters |
| `STUDIO_SESSION_SECRET` | As above |
| `ALLEZ_API_URL` | Only if the server's HTTP API isn't at the same address as its WebSocket |

## What's there

The layout follows what streamers already know from other studios and meeting apps:

- **Pre-join, "Ready to go live?":**
  - a large preview with round mic and camera toggles;
  - display name, room, and format (Vertical 9:16 or Horizontal 16:9);
  - **Live now:** the rooms that are on; **Manage** enters one without going on air;
  - camera, microphone and speaker, plus a **test pattern** and **test tone** for checking without devices.
- **Studio:**
  - **Header:** the room with a LIVE badge, viewers, time live, connection health, Settings, and **Go LIVE** or **End LIVE** (with a confirmation).
  - **Sources** (left): camera, microphone with a level bar, and screen share, each with a toggle.
  - **Canvas** (centre): in the chosen format, with a control bar underneath (Mute, Stop video, Share, Settings).
  - **Comments, Guests, Viewers** (right): join requests to accept or decline (also as toasts), who's on stage (mute one or all, camera off, off the stage), deleting a comment, and inviting or removing people.
- **In a live someone else is on** the header shows its LIVE badge and time, with **Leave**, **Go on air** and **End LIVE**. Record and Destinations work without going on air; saved destinations don't start by themselves there.
- **Before going live** you're in the room but not on air. Device and format changes apply live, without a reconnect.
- **Record and Destinations:** a Record button next to Go LIVE (everyone on stage, or the host only: the arrow beside it), and restream destinations (YouTube, Twitch, Facebook, custom RTMP) that start when you go live. Stream keys are kept for the browser session only.
- **Stream health:** Excellent, Good or Poor in the header, with a details card.
- **Summary:** duration, peak viewers and comments, and the recordings to download.
