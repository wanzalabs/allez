import 'package:flutter/material.dart';
import 'package:live_class/screens/classes_screen.dart';
import 'package:live_class/screens/sign_in_screen.dart';
import 'package:live_class/session/backend.dart';
import 'package:live_class/ui/theme.dart';

void main() => runApp(const LiveClassApp());

class LiveClassApp extends StatefulWidget {
  const LiveClassApp({super.key});

  @override
  State<LiveClassApp> createState() => _LiveClassAppState();
}

class _LiveClassAppState extends State<LiveClassApp> {
  final _backend = Backend();

  @override
  Widget build(BuildContext context) => MaterialApp(
    title: 'Live Class',
    debugShowCheckedModeBanner: false,
    theme: buildTheme(),
    home: _backend.user == null
        ? SignInScreen(backend: _backend, onSignedIn: () => setState(() {}))
        : ClassesScreen(
            backend: _backend,
            onSignOut: () => setState(() => _backend.user = null),
          ),
  );
}
