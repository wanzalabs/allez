import 'package:flutter/material.dart';
import 'package:live_class/session/backend.dart';
import 'package:live_class/ui/basics.dart';
import 'package:live_class/ui/theme.dart';

/// Asks who you are. The example has no passwords.
class SignInScreen extends StatefulWidget {
  const SignInScreen({
    required this.backend,
    required this.onSignedIn,
    super.key,
  });

  final Backend backend;
  final VoidCallback onSignedIn;

  @override
  State<SignInScreen> createState() => _SignInScreenState();
}

class _SignInScreenState extends State<SignInScreen> {
  final _name = TextEditingController();
  var _coach = false;
  var _busy = false;
  String? _error;

  @override
  void dispose() {
    _name.dispose();
    super.dispose();
  }

  Future<void> _signIn() async {
    if (_name.text.trim().isEmpty) {
      setState(() => _error = 'Enter your name.');
      return;
    }
    setState(() {
      _busy = true;
      _error = null;
    });
    try {
      await widget.backend.signIn(_name.text, coach: _coach);
      widget.onSignedIn();
    } on BackendException catch (e) {
      if (mounted) {
        setState(() {
          _busy = false;
          _error = e.message;
        });
      }
    }
  }

  @override
  Widget build(BuildContext context) => Scaffold(
    body: SafeArea(
      child: Center(
        child: SingleChildScrollView(
          padding: const EdgeInsets.all(24),
          child: ConstrainedBox(
            constraints: const BoxConstraints(maxWidth: 400),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                Text('Live Class', style: font(32, weight: FontWeight.w700)),
                const SizedBox(height: 4),
                Text(
                  'Train together, live.',
                  style: font(15, color: Palette.muted),
                ),
                const SizedBox(height: 32),
                TextField(
                  controller: _name,
                  maxLength: 40,
                  textCapitalization: TextCapitalization.words,
                  textInputAction: TextInputAction.done,
                  onSubmitted: (_) => _signIn(),
                  style: font(15),
                  cursorColor: Palette.red,
                  decoration: InputDecoration(
                    hintText: 'Your name',
                    hintStyle: font(15, color: Palette.muted),
                    counterText: '',
                    filled: true,
                    fillColor: Palette.field,
                    border: OutlineInputBorder(
                      borderRadius: BorderRadius.circular(14),
                      borderSide: BorderSide.none,
                    ),
                  ),
                ),
                const SizedBox(height: 12),
                Row(
                  spacing: 8,
                  children: [
                    Expanded(child: _role('Member', coach: false)),
                    Expanded(child: _role('Coach', coach: true)),
                  ],
                ),
                if (_error case final error?) ...[
                  const SizedBox(height: 12),
                  Text(error, style: font(13, color: Palette.redText)),
                ],
                const SizedBox(height: 20),
                BigButton(label: 'Continue', busy: _busy, onTap: _signIn),
              ],
            ),
          ),
        ),
      ),
    ),
  );

  Widget _role(String name, {required bool coach}) {
    final chosen = coach == _coach;
    return Semantics(
      inMutuallyExclusiveGroup: true,
      checked: chosen,
      child: Tap(
        label: name,
        onTap: () => setState(() => _coach = coach),
        child: Container(
          height: 48,
          alignment: Alignment.center,
          decoration: BoxDecoration(
            color: chosen ? const Color(0x29E0242A) : Palette.field,
            borderRadius: BorderRadius.circular(14),
            border: Border.all(color: chosen ? Palette.red : Palette.line),
          ),
          child: Text(name, style: font(14, weight: FontWeight.w600)),
        ),
      ),
    );
  }
}
