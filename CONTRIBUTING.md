# Contributing to Allez

Thank you for helping. For a small fix, open a pull request. For anything bigger, please open an issue first, so we can agree on the approach before you spend time on it.

## Set up

| To work on | You need |
|---|---|
| The server | Rust 1.85+, Python 3.10+, a C++ compiler. ffmpeg for recording and streaming |
| The web SDKs and the Studio | Node.js 22+, pnpm 9 |
| The Flutter SDK | Flutter 3.32+ |
| The docs | Node.js 22+ |

[Run a server](site/start/run-a-server.mdx) explains the first build.

## Checks

Run the ones for the part you changed. They also run on every pull request.

```bash
# Server
cd server && cargo test --workspace --features allez-media/mediasoup

# Web SDKs and Studio
cd web && pnpm install && pnpm build && pnpm typecheck && pnpm test

# Flutter SDK
cd sdk && flutter analyze && flutter test

# Example app and its backend
cd examples/class/app && flutter analyze && flutter test
cd examples/class/server && npm test
```

Some server tests need a database or storage, and are skipped without them:

| Variable | For |
|---|---|
| `ALLEZ_TEST_DATABASE_URL` | A Postgres to test with. Use an empty one |
| `ALLEZ_TEST_STORAGE_URL`, `ALLEZ_TEST_STORAGE_KEY_ID`, `ALLEZ_TEST_STORAGE_SECRET` | An S3-compatible bucket, such as MinIO |

## Changing a message

The messages between the server and the SDKs are defined once, in `protocol/schema/v0`. The Rust, Dart and TypeScript types are generated. Never edit those by hand:

```bash
python3 protocol/scripts/codegen.py
dart format sdk/lib/src/protocol/generated
```

Within version 0, only add: new optional fields, new messages, new values. [protocol/README.md](protocol/README.md) has the rules.

## Changing the server's image

```bash
docker build -f server/Dockerfile -t allez .
docker run --rm -p 7880:7880 -p 40000-40001:40000-40001/udp allez dev --announce <your address> | tee dev.log
node scripts/quickstart-test.mjs dev.log
```

The last line follows the web quickstart from the docs in Chrome, and fails unless a viewer sees and hears the host. Build the web packages first.

## Pull requests

- Keep each one to a single change.
- Add a test that fails without your change.
- If people who use Allez will notice it, update the docs in `site/`.
- Say in the description what you changed, why, and how you checked it.

By contributing, you agree that your work is licensed under the [Apache License 2.0](LICENSE).
