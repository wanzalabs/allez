import 'dart:convert';
import 'dart:io';

/// Someone who signed in to the example backend.
class User {
  const User({required this.session, required this.name, required this.coach});

  final String session;
  final String name;
  final bool coach;
}

/// A class in the list.
class ClassInfo {
  const ClassInfo({
    required this.id,
    required this.title,
    required this.coach,
    required this.time,
    required this.minutes,
    required this.live,
    required this.people,
  });

  ClassInfo.fromJson(Map<String, dynamic> json)
    : id = json['id'] as String,
      title = json['title'] as String,
      coach = json['coach'] as String,
      time = json['time'] as String,
      minutes = json['minutes'] as int,
      live = json['live'] as bool,
      people = json['people'] as int;

  final String id;
  final String title;
  final String coach;
  final String time;
  final int minutes;
  final bool live;
  final int people;
}

/// The backend refused, or can't be reached ([code] `offline`).
class BackendException implements Exception {
  const BackendException(this.code);

  final String code;

  /// What to tell the person.
  String get message => switch (code) {
    'offline' => "Can't reach the server. Check your connection.",
    'signed_out' => 'You were signed out. Sign in again.',
    'not_live' => "This class isn't live.",
    _ => 'Something went wrong. Try again.',
  };

  @override
  String toString() => 'BackendException: $code';
}

/// The example backend (`examples/class/server`).
class Backend {
  Backend() : _url = Uri.parse(_given.isEmpty ? _onThisComputer : _given);

  static const _given = String.fromEnvironment('BACKEND_URL');

  /// `10.0.2.2` is the computer, seen from an Android emulator. The iOS
  /// simulator shares the computer's own address.
  static String get _onThisComputer =>
      Platform.isAndroid ? 'http://10.0.2.2:8080' : 'http://127.0.0.1:8080';

  final Uri _url;
  final _http = HttpClient()..connectionTimeout = const Duration(seconds: 5);

  /// Who is signed in.
  User? user;

  Future<User> signIn(String name, {required bool coach}) async {
    final json = await _call('POST', '/sign-in', {
      'name': name,
      'coach': coach,
    });
    return user = User(
      session: json['session'] as String,
      name: json['name'] as String,
      coach: json['coach'] as bool,
    );
  }

  /// The name of someone who isn't in the room any more.
  Future<String> nameOf(String userId) async =>
      (await _call('GET', '/users/$userId'))['name'] as String;

  Future<List<ClassInfo>> classes() async => [
    for (final c in await _call('GET', '/classes') as List)
      ClassInfo.fromJson(c as Map<String, dynamic>),
  ];

  /// Opens the class. Only for coaches.
  Future<void> start(String classId) =>
      _call('POST', '/classes/$classId/start');

  /// The live server's address, and a token to get in.
  Future<({Uri url, String token})> access(String classId) async {
    final json = await _call('POST', '/classes/$classId/token');
    return (
      url: Uri.parse(json['url'] as String),
      token: json['token'] as String,
    );
  }

  Future<dynamic> _call(String method, String path, [Object? body]) async {
    final int status;
    final dynamic json;
    try {
      final request = await _http.openUrl(method, _url.resolve(path));
      if (user case final user?) {
        request.headers.set('authorization', 'Bearer ${user.session}');
      }
      request.headers.contentType = ContentType.json;
      if (body != null) request.write(jsonEncode(body));
      final response = await request.close().timeout(
        const Duration(seconds: 10),
      );
      status = response.statusCode;
      json = jsonDecode(await utf8.decodeStream(response));
    } on Exception {
      throw const BackendException('offline');
    }
    if (status != 200) throw BackendException((json as Map)['error'] as String);
    return json;
  }
}
