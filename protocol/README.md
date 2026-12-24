# protocol (v0)

The source of truth for every message between the SDKs and the server, plus the Server API and webhooks. How they are used: [Protocol](../site/reference/protocol.mdx).

## Layout
| Path | What |
|---|---|
| `schema/v0/*.schema.json` | Source schemas (JSON Schema **draft-07**, `definitions`). Names are unique across files |
| `schema/v0/registry.json` | Every message type `t`: direction, kind (request/event/command), payload and result definitions |
| `examples/v0/*.json` | Example messages; `09-invalid.json` holds examples that **must fail** |
| `scripts/bundle.py` | Merges the sources into `dist/v0/protocol.bundle.json` (generated, don't edit) |
| `scripts/validate.py` | Zero-dependency checks: refs resolve, keyword subset only, registry consistent, all examples behave |
| `scripts/codegen.py` + `scripts/gen/` | **Our own generator** (no dependencies): schema → IR (`model.py`) → Dart (`dart.py`), Rust/serde (`rust.py`) and TypeScript, plus message dispatch from the registry |

| File | Covers |
|---|---|
| `common` | IDs, time, roles, capabilities, error codes, participant, track, layer, invite, chat message, state entry |
| `room` | Room policy (state schema, data topics, co-host mode, recording), room info, self info, snapshot, counts |
| `envelope` | The frame envelope, error payload, JWT token claims |
| `session` | Join/resume, auth renew, ping/pong, presence events, room state requests/events |
| `roles` | Role changes, co-host invitations, moderation |
| `media` | Transports, produce/subscribe, visibility/preference/data saver, track and subscription events, stats |
| `data` | Data topics (open/subscribe, WebSocket fallback), chat, egress events |
| `server_api` | REST bodies (rooms, kick, state patch, data publish, egress) and webhook events |

## Run
```bash
python3 protocol/scripts/codegen.py          # validates, then generates Dart, Rust and TypeScript
cd sdk && dart analyze && dart run tool/roundtrip.dart
cd server && cargo test
```
Every example that must fail does, and all valid ones round-trip unchanged through the generated types.

## Generated output
| Language | Path | What you get |
|---|---|---|
| Dart | `sdk/lib/src/protocol/generated/` | Immutable classes with `fromJson`/`toJson`; enums with a `$unknown` fallback for forward compatibility; `MessageTypes` constants; decoder maps by `t` (`serverMessageDecoders`, `resultDecoders`, `clientMessageDecoders`) |
| Rust | `server/crates/protocol/src/generated/` | serde structs and enums; `ClientMessage` / `ServerMessage` enums with `decode(t, d)`, `message_type()` and `payload()`; `check_result` for replies |
| TypeScript | `web/packages/client/src/protocol/generated/` | Types for every message, and the lists of event and command types |

**Generated types check shape, not every rule.** Patterns, lengths and ranges are enforced by schema validation, not by the types.

## Rules
- **Draft-07 with a small keyword subset** (see `KEYWORDS` in `validate.py`), so the generator stays small and predictable. Using anything else fails validation.
- **Additive only within v0.** New optional fields, new types and new enum values are fine. Removing or renaming something needs v1.
- **Binary data frames** (CBOR samples and batches) are not JSON. [Protocol](../site/reference/protocol.mdx#data-topics) describes them, and each SDK implements them by hand.
- **Absent ≡ null for optional fields.** Encoders omit optional fields that are null; decoders treat a missing optional field and an explicit `null` the same.
- **mediasoup structures** (`MediasoupObject`) pass through opaque.
