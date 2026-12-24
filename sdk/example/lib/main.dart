import 'package:flutter/material.dart';
import 'package:allez/allez.dart';
import 'package:allez_example/config.dart';
import 'package:allez_example/room_screen.dart';

void main() {
  configureAllezLogging(
    (level, message, {error, stackTrace}) =>
        debugPrint('[allez ${level.name}] $message ${error ?? ''}'),
    minLevel: AllezLogLevel.debug,
  );
  runApp(const ExampleApp());
}

/// Allez example: one app, host or viewer by --dart-define.
class ExampleApp extends StatelessWidget {
  /// Creates the app.
  const ExampleApp({super.key});

  @override
  Widget build(BuildContext context) {
    return MaterialApp(
      title: 'allez example',
      theme: ThemeData(colorSchemeSeed: Colors.teal, useMaterial3: true),
      home: ExampleConfig.token.isEmpty
          ? const _MissingToken()
          : const RoomScreen(),
    );
  }
}

class _MissingToken extends StatelessWidget {
  const _MissingToken();

  @override
  Widget build(BuildContext context) => const Scaffold(
    body: Center(
      child: Padding(
        padding: EdgeInsets.all(24),
        child: Text('Run with --dart-define=ALLEZ_TOKEN=<token>'),
      ),
    ),
  );
}
