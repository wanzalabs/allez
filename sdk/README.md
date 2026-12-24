# Allez for Flutter

Live rooms for Android and iOS: video, audio, chat, shared state and data topics. It connects to an [Allez server](https://github.com/wanzalabs/allez).

```dart
import 'package:allez/allez.dart';

final room = await LiveRoom.connect(
  url: Uri.parse('wss://rtc.example.com/v0/ws'),
  tokenProvider: fetchToken, // from your backend
);
```

- **[Quickstart](https://allez.wanzalabs.com/start/flutter):** a live screen, step by step.
- **[Reference](https://allez.wanzalabs.com/reference/flutter):** everything the package has.
- **[Run a server](https://allez.wanzalabs.com/start/run-a-server):** the package connects to a server that you run yourself.
- **[Example app](https://github.com/wanzalabs/allez/tree/main/examples/class):** a complete live class.

It needs Flutter 3.32 or newer, Android 7.0 (API 24) or newer, and a real device for the camera on iOS.
