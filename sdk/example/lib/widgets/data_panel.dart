import 'package:flutter/material.dart';
import 'package:allez/allez.dart';

/// Each publisher's newest sample of one data topic.
class DataPanel extends StatelessWidget {
  /// Creates the panel for [topic] in [room].
  const DataPanel(this.room, this.topic, {super.key});

  /// The room.
  final LiveRoom room;

  /// The topic shown.
  final String topic;

  @override
  Widget build(BuildContext context) => Card(
    child: Padding(
      padding: const EdgeInsets.all(8),
      child: ValueListenableBuilder(
        valueListenable: room.data.latest(topic),
        builder: (context, latest, _) => Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          mainAxisSize: MainAxisSize.min,
          children: [
            Text('data: $topic', style: Theme.of(context).textTheme.labelLarge),
            if (latest.isEmpty) const Text('no samples yet'),
            for (final s in latest.values) Text('${s.from}: ${s.payload}'),
            ValueListenableBuilder(
              valueListenable: room.data.aggregates(topic),
              builder: (context, agg, _) => agg.isEmpty
                  ? const SizedBox.shrink()
                  : Text('aggregates: $agg'),
            ),
          ],
        ),
      ),
    ),
  );
}
