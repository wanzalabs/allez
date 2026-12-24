import 'dart:math';

import 'package:flutter/material.dart';
import 'package:live_class/screens/coach_self.dart';
import 'package:live_class/screens/coach_strip.dart';
import 'package:live_class/screens/coach_tile.dart';
import 'package:live_class/session/class_session.dart';
import 'package:live_class/session/stage.dart';
import 'package:live_class/ui/theme.dart';
import 'package:allez/allez.dart';

/// Everyone in the class, as the coach sees them.
class CoachGrid extends StatefulWidget {
  const CoachGrid({
    required this.session,
    required this.columns,
    required this.onTap,
    this.tileHeight = 140,
    this.bottom = 0,
    super.key,
  });

  final ClassSession session;

  /// The most columns. Fewer people get fewer.
  final int columns;

  /// How low a tile may get. With few people the tiles grow to use the
  /// screen; with many they stay this high, and the grid scrolls.
  final double tileHeight;

  /// Room below the last row, for what floats over the grid.
  final double bottom;
  final VoidCallback onTap;

  @override
  State<CoachGrid> createState() => _CoachGridState();
}

class _CoachGridState extends State<CoachGrid> {
  static const _gap = 8.0;

  /// The most height for a tile's width, so that two people get tiles and not
  /// two narrow strips. One person alone gets all the room.
  static const _longest = 1.4;
  final _scroll = ScrollController();

  @override
  void dispose() {
    _scroll.dispose();
    super.dispose();
  }

  Widget _strip(Widget large, List<LiveParticipant> others) => CoachStrip(
    session: widget.session,
    large: large,
    others: others,
    bottom: widget.bottom,
    onTap: widget.onTap,
  );

  @override
  Widget build(BuildContext context) {
    final session = widget.session;
    final people = session.members;
    if (session.sharedScreen case final screen?) {
      return _strip(ScreenTile(session: session, track: screen), people);
    }
    if (people.isEmpty) {
      return Padding(
        padding: EdgeInsets.only(bottom: widget.bottom),
        child: NobodyYet(session),
      );
    }
    // Their own video is small already, whoever is in the spotlight.
    final spotlit = session.spotlit;
    if (spotlit != null && spotlit.id != session.state.selfId) {
      return _strip(
        CoachTile(
          key: ValueKey(spotlit.id),
          session: session,
          person: spotlit,
          onTap: widget.onTap,
        ),
        people.where((p) => p.id != spotlit.id).toList(),
      );
    }
    return LayoutBuilder(
      builder: (context, box) {
        final columns = min(people.length, widget.columns);
        final rows = (people.length / columns).ceil();
        final space = box.maxHeight - widget.bottom;
        final filled = (space - _gap * (rows - 1)) / rows;
        final scrolls = filled < widget.tileHeight;
        final width = (box.maxWidth - _gap * (columns - 1)) / columns;
        final height = scrolls
            ? widget.tileHeight
            : people.length == 1
            ? filled
            : min(filled, width * _longest);
        final showMore = scrolls && widget.bottom == 0;
        return Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            Expanded(
              child: GridView.builder(
                controller: _scroll,
                physics: scrolls ? null : const NeverScrollableScrollPhysics(),
                padding: EdgeInsets.only(bottom: widget.bottom),
                gridDelegate: SliverGridDelegateWithFixedCrossAxisCount(
                  crossAxisCount: columns,
                  mainAxisSpacing: _gap,
                  crossAxisSpacing: _gap,
                  mainAxisExtent: height,
                ),
                itemCount: people.length,
                itemBuilder: (_, i) => CoachTile(
                  key: ValueKey(people[i].id),
                  session: widget.session,
                  person: people[i],
                  onTap: widget.onTap,
                ),
              ),
            ),
            if (showMore)
              ListenableBuilder(
                listenable: _scroll,
                builder: (_, _) {
                  final offset = _scroll.hasClients ? _scroll.offset : 0.0;
                  // A row counts as seen when most of it is on screen.
                  final seen = (offset + space - 20) / (height + _gap);
                  return _More(people.length - seen.round() * columns);
                },
              ),
          ],
        );
      },
    );
  }
}

class _More extends StatelessWidget {
  const _More(this.count);

  final int count;

  @override
  Widget build(BuildContext context) => SizedBox(
    height: 20,
    child: Center(
      child: count <= 0
          ? null
          : Text(
              'Scroll for $count more ${count == 1 ? 'attendee' : 'attendees'}',
              style: font(11, color: Palette.muted),
            ),
    ),
  );
}
