import 'dart:async';

import 'package:flutter/material.dart';
import 'package:live_class/screens/class_screen.dart';
import 'package:live_class/session/backend.dart';
import 'package:live_class/ui/basics.dart';
import 'package:live_class/ui/icons.dart';
import 'package:live_class/ui/pills.dart';
import 'package:live_class/ui/theme.dart';

/// Today's classes. It looks again every few seconds, so a class turns red
/// when its coach goes live.
class ClassesScreen extends StatefulWidget {
  const ClassesScreen({
    required this.backend,
    required this.onSignOut,
    super.key,
  });

  final Backend backend;
  final VoidCallback onSignOut;

  @override
  State<ClassesScreen> createState() => _ClassesScreenState();
}

class _ClassesScreenState extends State<ClassesScreen> {
  late final Timer _timer;
  List<ClassInfo>? _classes;
  String? _error;

  @override
  void initState() {
    super.initState();
    unawaited(_load());
    _timer = Timer.periodic(const Duration(seconds: 3), (_) {
      if (TickerMode.valuesOf(context).enabled) unawaited(_load());
    });
  }

  @override
  void dispose() {
    _timer.cancel();
    super.dispose();
  }

  Future<void> _load() async {
    try {
      final classes = await widget.backend.classes();
      if (mounted) {
        setState(() {
          _classes = classes;
          _error = null;
        });
      }
    } on BackendException catch (e) {
      if (!mounted) return;
      if (e.code == 'signed_out') return widget.onSignOut();
      setState(() => _error = e.message);
    }
  }

  Future<void> _open(ClassInfo info) async {
    await Navigator.push(
      context,
      MaterialPageRoute<void>(
        builder: (_) => ClassScreen(backend: widget.backend, info: info),
      ),
    );
    await _load();
  }

  @override
  Widget build(BuildContext context) {
    final user = widget.backend.user!;
    final classes = _classes;
    return Scaffold(
      body: SafeArea(
        child: ListView(
          padding: const EdgeInsets.fromLTRB(20, 20, 20, 24),
          children: [
            Row(
              children: [
                Expanded(
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    spacing: 2,
                    children: [
                      Text('Classes', style: font(28, weight: FontWeight.w700)),
                      Text(
                        user.coach ? 'Coach ${user.name}' : user.name,
                        style: font(13, color: Palette.muted),
                      ),
                    ],
                  ),
                ),
                RoundButton(
                  icon: AppIcons.leave,
                  label: 'Sign out',
                  onTap: widget.onSignOut,
                ),
              ],
            ),
            const SizedBox(height: 20),
            if (_error case final error?)
              Padding(
                padding: const EdgeInsets.only(bottom: 12),
                child: Text(error, style: font(13, color: Palette.redText)),
              ),
            if (classes == null && _error == null)
              const Padding(
                padding: EdgeInsets.all(40),
                child: Center(
                  child: CircularProgressIndicator(color: Palette.red),
                ),
              ),
            for (final info in classes ?? const <ClassInfo>[])
              Padding(
                padding: const EdgeInsets.only(bottom: 10),
                child: _ClassCard(
                  info: info,
                  coach: user.coach,
                  onTap: info.live || user.coach ? () => _open(info) : null,
                ),
              ),
          ],
        ),
      ),
    );
  }
}

class _ClassCard extends StatelessWidget {
  const _ClassCard({
    required this.info,
    required this.coach,
    required this.onTap,
  });

  final ClassInfo info;
  final bool coach;
  final VoidCallback? onTap;

  @override
  Widget build(BuildContext context) => Tap(
    label:
        '${info.title}, Coach ${info.coach}, ${info.live ? 'live now' : info.time}',
    onTap: onTap,
    child: Container(
      padding: const EdgeInsets.all(16),
      decoration: BoxDecoration(
        color: Palette.sheet,
        borderRadius: BorderRadius.circular(16),
        border: Border.all(
          color: info.live ? const Color(0x73E0242A) : Palette.line,
        ),
      ),
      child: Row(
        spacing: 12,
        children: [
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              spacing: 6,
              children: [
                if (info.live)
                  Container(
                    padding: const EdgeInsets.symmetric(
                      horizontal: 8,
                      vertical: 4,
                    ),
                    decoration: BoxDecoration(
                      color: Palette.red,
                      borderRadius: BorderRadius.circular(999),
                    ),
                    child: Row(
                      mainAxisSize: MainAxisSize.min,
                      spacing: 6,
                      children: [
                        const Dot(color: Palette.text, size: 6),
                        Text('LIVE', style: font(11, weight: FontWeight.w700)),
                      ],
                    ),
                  )
                else
                  Text(
                    info.time,
                    style: font(
                      13,
                      weight: FontWeight.w700,
                      color: Palette.redText,
                      num: true,
                    ),
                  ),
                Text(info.title, style: font(16, weight: FontWeight.w700)),
                Text(
                  'Coach ${info.coach} · ${info.minutes} min'
                  '${info.live ? ' · ${info.people} in class' : ''}',
                  style: font(13, color: Palette.muted),
                ),
              ],
            ),
          ),
          if (info.live || coach)
            Container(
              height: 36,
              padding: const EdgeInsets.symmetric(horizontal: 16),
              decoration: BoxDecoration(
                color: info.live ? Palette.red : Palette.field,
                borderRadius: BorderRadius.circular(999),
              ),
              child: Center(
                widthFactor: 1,
                child: Text(
                  coach ? (info.live ? 'Return' : 'Start') : 'Join',
                  style: font(13, weight: FontWeight.w700),
                ),
              ),
            ),
        ],
      ),
    ),
  );
}
