import 'dart:convert';

/// Reads `exp` from a JWT payload, unverified (the server verifies tokens;
/// the SDK only needs the expiry to schedule renewal). Null if unreadable.
DateTime? tokenExpiry(String token) {
  final parts = token.split('.');
  if (parts.length != 3) return null;
  try {
    final payload = utf8.decode(
      base64Url.decode(base64Url.normalize(parts[1])),
    );
    final exp = (jsonDecode(payload) as Map<String, dynamic>)['exp'];
    return exp is num
        ? DateTime.fromMillisecondsSinceEpoch(exp.toInt() * 1000, isUtc: true)
        : null;
  } on FormatException {
    return null;
  }
}
