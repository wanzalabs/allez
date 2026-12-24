import 'package:flutter/material.dart';

/// The app's colors.
abstract final class Palette {
  static const background = Color(0xFF0B0B0C);
  static const sheet = Color(0xFF141416);
  static const panel = Color(0xFF131315);
  static const field = Color(0xFF1F1F23);
  static const control = Color(0xFF1A1A1D);
  static const chip = Color(0xFF222226);
  static const avatar = Color(0xFF2E2E33);
  static const row = Color(0xFF1B1B1E);
  static const bubble = Color(0xFF17171A);
  static const red = Color(0xFFE0242A);
  static const redText = Color(0xFFFF6B6F);
  static const text = Color(0xFFF5F5F7);
  static const soft = Color(0xFFC4C4CC);
  static const muted = Color(0xFFA1A1AA);
  static const green = Color(0xFF4ADE80);
  static const amber = Color(0xFFFBBF24);
  static const blue = Color(0xFF60A5FA);
  static const grey = Color(0xFF71717A);
  static const line = Color(0x14FFFFFF);
}

/// The app's theme.
ThemeData buildTheme() => ThemeData(
  brightness: Brightness.dark,
  fontFamily: 'Inter',
  scaffoldBackgroundColor: Palette.background,
  colorScheme: const ColorScheme.dark(
    primary: Palette.red,
    surface: Palette.background,
    onSurface: Palette.text,
  ),
  splashFactory: NoSplash.splashFactory,
);

/// Text in the app's font. [num] keeps digits the same width, so a running
/// clock doesn't shake.
TextStyle font(
  double size, {
  FontWeight weight = FontWeight.w400,
  Color color = Palette.text,
  double? height,
  double spacing = 0,
  bool num = false,
}) => TextStyle(
  fontFamily: 'Inter',
  fontSize: size,
  fontWeight: weight,
  fontVariations: [FontVariation.weight(weight.value.toDouble())],
  color: color,
  height: height,
  letterSpacing: spacing,
  fontFeatures: num ? const [FontFeature.tabularFigures()] : null,
);
