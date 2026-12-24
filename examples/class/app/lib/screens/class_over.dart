import 'package:flutter/material.dart';
import 'package:live_class/ui/basics.dart';
import 'package:live_class/ui/theme.dart';

/// The class is over for this person, or they couldn't get in.
class ClassOver extends StatelessWidget {
  const ClassOver({
    required this.title,
    required this.text,
    required this.onClose,
    this.onRetry,
    super.key,
  });

  final String title;
  final String text;
  final VoidCallback onClose;
  final VoidCallback? onRetry;

  @override
  Widget build(BuildContext context) => SafeArea(
    child: Center(
      child: ConstrainedBox(
        constraints: const BoxConstraints(maxWidth: 360),
        child: Padding(
          padding: const EdgeInsets.all(24),
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.stretch,
            spacing: 10,
            children: [
              Text(
                title,
                textAlign: TextAlign.center,
                style: font(22, weight: FontWeight.w700),
              ),
              Text(
                text,
                textAlign: TextAlign.center,
                style: font(14, color: Palette.muted, height: 1.45),
              ),
              const SizedBox(height: 10),
              if (onRetry != null)
                BigButton(label: 'Try again', onTap: onRetry),
              BigButton(
                label: 'Back to classes',
                primary: onRetry == null,
                onTap: onClose,
              ),
            ],
          ),
        ),
      ),
    ),
  );
}

/// Over the class while the connection comes back. Everything stays where
/// it was.
class Reconnecting extends StatelessWidget {
  const Reconnecting({super.key});

  @override
  Widget build(BuildContext context) => ColoredBox(
    color: const Color(0x73000000),
    child: Center(
      child: Glass(
        padding: const EdgeInsets.symmetric(horizontal: 16, vertical: 10),
        child: Row(
          mainAxisSize: MainAxisSize.min,
          spacing: 10,
          children: [
            const SizedBox.square(
              dimension: 14,
              child: CircularProgressIndicator(
                strokeWidth: 2,
                color: Palette.text,
              ),
            ),
            Text('Reconnecting…', style: font(13, weight: FontWeight.w600)),
          ],
        ),
      ),
    ),
  );
}
