import 'package:flutter/widgets.dart';
import 'package:live_class/ui/theme.dart';

/// The app's icons: line drawings in a box of 24 by 24. Each is a list of
/// SVG paths, `rect x y width height radius` or `circle x y radius`.
enum AppIcons {
  camera(['rect 3 6 13 12 2', 'M16 10l5-3v10l-5-3z']),
  cameraOff(['rect 3 6 13 12 2', 'M16 10l5-3v10l-5-3z', 'M3 3l18 18']),
  mic(['rect 9 3 6 11 3', 'M5 11a7 7 0 0 0 14 0M12 18v3']),
  micOff(['rect 9 3 6 11 3', 'M5 11a7 7 0 0 0 14 0M12 18v3M3 3l18 18']),
  eye(['M2 12s4-7 10-7 10 7 10 7-4 7-10 7S2 12 2 12z', 'circle 12 12 3']),
  eyeOff([
    'M3 3l18 18M10.6 5.1A10 10 0 0 1 12 5c6 0 10 7 10 7a17 17 0 0 1-3 3.6'
        'M6.6 6.6A17 17 0 0 0 2 12s4 7 10 7a9.7 9.7 0 0 0 5.4-1.6',
  ]),
  close(['M6 6l12 12M18 6L6 18']),
  down(['M6 9l6 6 6-6']),
  right(['M9 6l6 6-6 6']),
  hideRight(['M13 6l6 6-6 6M5 6l6 6-6 6']),
  send(['M4 12l16-8-6 16-2-7z']),
  chat(['M21 12a8 8 0 0 1-12 7l-6 2 2-5a8 8 0 1 1 16-4z']),
  people([
    'circle 9 8 3.5',
    'M2 20a7 7 0 0 1 14 0M16 4a3.5 3.5 0 0 1 0 7M18 14a6 6 0 0 1 4 6',
  ]),
  invite(['circle 9 8 4', 'M2 21a7 7 0 0 1 14 0M19 8v6M16 11h6']),
  remove(['circle 9 8 4', 'M2 21a7 7 0 0 1 14 0M16 11h6']),
  muteAll([
    'circle 7.5 8 3',
    'M2 19.5a5.5 5.5 0 0 1 11 0M13 5.2a3 3 0 0 1 0 5.6',
    'rect 16.5 9.5 4 7 2',
    'M14.5 20.5l8-13',
  ]),
  leave(['M15 3h4a2 2 0 0 1 2 2v14a2 2 0 0 1-2 2h-4M10 17l5-5-5-5M15 12H3']),
  portrait(['rect 7 2 10 20 2']),
  landscape(['rect 2 7 20 10 2']),
  reps([
    'M17 2l4 4-4 4M3 11V9a3 3 0 0 1 3-3h15M7 22l-4-4 4-4M21 13v2a3 3 0 0 1-3 3H3',
  ]),
  plus(['M12 5v14M5 12h14']),
  timer(['circle 12 13 8', 'M12 9v4l2 2M9 2h6']),
  check(['M5 12l5 5 9-10']);

  const AppIcons(this.shapes);

  /// What to draw.
  final List<String> shapes;
}

/// Draws one of [AppIcons].
class AppIcon extends StatelessWidget {
  const AppIcon(
    this.icon, {
    this.size = 18,
    this.color = Palette.text,
    super.key,
  });

  final AppIcons icon;
  final double size;
  final Color color;

  @override
  Widget build(BuildContext context) =>
      CustomPaint(size: Size.square(size), painter: _IconPainter(icon, color));
}

class _IconPainter extends CustomPainter {
  _IconPainter(this.icon, this.color);

  final AppIcons icon;
  final Color color;
  static final _paths = <AppIcons, Path>{};

  @override
  void paint(Canvas canvas, Size size) {
    canvas.scale(size.width / 24);
    canvas.drawPath(
      _paths[icon] ??= _pathOf(icon.shapes),
      Paint()
        ..color = color
        ..style = PaintingStyle.stroke
        ..strokeWidth = 2
        ..strokeCap = StrokeCap.round
        ..strokeJoin = StrokeJoin.round,
    );
  }

  @override
  bool shouldRepaint(_IconPainter old) =>
      old.icon != icon || old.color != color;
}

Path _pathOf(List<String> shapes) {
  final all = Path();
  for (final shape in shapes) {
    final words = shape.split(' ');
    double at(int i) => double.parse(words[i]);
    switch (words.first) {
      case 'rect':
        final box = Rect.fromLTWH(at(1), at(2), at(3), at(4));
        all.addRRect(RRect.fromRectAndRadius(box, Radius.circular(at(5))));
      case 'circle':
        all.addOval(
          Rect.fromCircle(center: Offset(at(1), at(2)), radius: at(3)),
        );
      default:
        all.addPath(_SvgPath(shape).path, Offset.zero);
    }
  }
  return all;
}

/// Reads the part of the SVG path language that the icons use.
class _SvgPath {
  _SvgPath(String source)
    : _tokens = RegExp(
        r'[A-Za-z]|-?(?:\d*\.\d+|\d+)',
      ).allMatches(source).map((m) => m[0]!).toList() {
    var command = '';
    while (_next < _tokens.length) {
      if (RegExp('[A-Za-z]').hasMatch(_tokens[_next])) {
        command = _tokens[_next++];
      }
      _draw(command);
      if (command == 'M') command = 'L';
      if (command == 'm') command = 'l';
    }
  }

  final path = Path();
  final List<String> _tokens;
  var _next = 0;
  var _at = Offset.zero;
  var _start = Offset.zero;
  var _lastControl = Offset.zero;

  double _number() => double.parse(_tokens[_next++]);

  void _draw(String command) {
    final relative = command == command.toLowerCase();
    final from = relative ? _at : Offset.zero;
    Offset point() => from + Offset(_number(), _number());
    var control = Offset.infinite;
    switch (command.toUpperCase()) {
      case 'M':
        _at = _start = point();
        path.moveTo(_at.dx, _at.dy);
      case 'L':
        _line(point());
      case 'H':
        _line(Offset(from.dx + _number(), _at.dy));
      case 'V':
        _line(Offset(_at.dx, from.dy + _number()));
      case 'C':
        final (a, b, end) = (point(), point(), point());
        path.cubicTo(a.dx, a.dy, b.dx, b.dy, end.dx, end.dy);
        control = b;
        _at = end;
      case 'S':
        final (b, end) = (point(), point());
        final a = _lastControl.isInfinite ? _at : _at * 2 - _lastControl;
        path.cubicTo(a.dx, a.dy, b.dx, b.dy, end.dx, end.dy);
        control = b;
        _at = end;
      case 'A':
        final radius = Radius.elliptical(_number(), _number());
        final turn = _number();
        final (large, sweep) = (_number() == 1, _number() == 1);
        _at = point();
        path.arcToPoint(
          _at,
          radius: radius,
          rotation: turn,
          largeArc: large,
          clockwise: sweep,
        );
      case 'Z':
        path.close();
        _at = _start;
      default:
        throw FormatException('path command $command');
    }
    _lastControl = control;
  }

  void _line(Offset to) {
    path.lineTo(to.dx, to.dy);
    _at = to;
  }
}
