import 'dart:async';

import 'package:flutter/material.dart';
import 'package:allez/allez.dart';

/// Your quality level from the server, and a data-saver picker.
class QualityBar extends StatelessWidget {
  /// Creates the bar for [room].
  const QualityBar(this.room, {super.key});

  /// The room.
  final LiveRoom room;

  static const _choices = {
    LiveLevel.l0: 'Saver off',
    LiveLevel.l1: 'Saver L1',
    LiveLevel.l2: 'Saver L2',
    LiveLevel.l4: 'Audio only',
    LiveLevel.l5: 'Data only',
  };

  @override
  Widget build(BuildContext context) => Card(
    child: Padding(
      padding: const EdgeInsets.symmetric(horizontal: 8),
      child: Row(
        mainAxisSize: MainAxisSize.min,
        children: [
          ValueListenableBuilder(
            valueListenable: room.quality.level,
            builder: (context, level, _) =>
                Text('Level ${level.name.toUpperCase()}'),
          ),
          const SizedBox(width: 8),
          _SaverPicker(room, _choices),
        ],
      ),
    ),
  );
}

class _SaverPicker extends StatefulWidget {
  const _SaverPicker(this.room, this.choices);

  final LiveRoom room;
  final Map<LiveLevel, String> choices;

  @override
  State<_SaverPicker> createState() => _SaverPickerState();
}

class _SaverPickerState extends State<_SaverPicker> {
  @override
  Widget build(BuildContext context) => DropdownButton<LiveLevel>(
    value: widget.room.quality.dataSaver,
    underline: const SizedBox.shrink(),
    items: [
      for (final MapEntry(key: level, value: label) in widget.choices.entries)
        DropdownMenuItem(value: level, child: Text(label)),
    ],
    onChanged: (level) {
      if (level == null) return;
      debugPrint('ALLEZ_SAVER set ${level.name}');
      unawaited(widget.room.quality.setDataSaver(level));
      setState(() {});
    },
  );
}
