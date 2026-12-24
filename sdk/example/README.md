# Minimal example

One screen that joins a room as a host or a viewer. Start `allez dev` first, and use a token that it prints.

```bash
flutter run \
  --dart-define=ALLEZ_URL=ws://10.0.2.2:7880/v0/ws \
  --dart-define=ALLEZ_TOKEN=<token>
```

`10.0.2.2` is your computer, as an Android emulator sees it. On a phone, use the address that the server printed.
