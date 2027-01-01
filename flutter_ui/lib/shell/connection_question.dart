import 'package:flutter/widgets.dart';

import '../l10n/strings.dart';
import '../src/rust/api/connections.dart';
import '../widgets/controls.dart';
import 'question_window.dart';

String computerLabel(String name) {
  String isolate(String part) =>
      part.isEmpty ? '\u2060' : '\u2066$part\u2069';
  return isolate(name.split(r'\').map(isolate).join(r'\'));
}

Future<bool> askConnection(
    BuildContext context, BridgeConnection request) async {
  final location = computerLabel(request.location);
  return _ask(context,
      title: l10n.connectToDrive,
      text: l10n.connectionFiles(request.count, location),
      named: location,
      keyPrefix: 'connection',
      allow: l10n.connectionAllow);
}

Future<bool> askConversion(BuildContext context, int files) =>
    _ask(context,
        title: l10n.convert3dFiles,
        text: l10n.conversionFiles(files),
        keyPrefix: 'conversion',
        allow: l10n.conversionAllow);

Future<bool> _ask(BuildContext context,
    {required String title,
    required String text,
    String named = '',
    required String keyPrefix,
    required String allow}) async {
  if (!context.mounted) return false;
  final t = ThemeScope.of(context).theme;
  final at = text.indexOf(named);
  return await showLumitModal<bool>(
        context: context,
        builder: (close) => Semantics(
          scopesRoute: true,
          namesRoute: true,
          liveRegion: true,
          explicitChildNodes: true,
          label: '$title\n$text',
          child: QuestionWindow(
            title: title,
            content: Text.rich(
              TextSpan(children: [
                TextSpan(text: text.substring(0, at)),
                TextSpan(
                    text: named, style: TextStyle(color: t.textPrimary)),
                TextSpan(text: text.substring(at + named.length)),
              ]),
              style: t.body.copyWith(color: t.textSecondary, height: 1.4),
            ),
            keyPrefix: keyPrefix,
            onClose: () => close(false),
            stacked: MediaQuery.sizeOf(context).width < 320,
            actions: [
              Semantics(
                button: true,
                child: questionFilled('$keyPrefix-later', l10n.connectionNotNow,
                    () => close(false)),
              ),
              Semantics(
                button: true,
                child: questionPlain(
                    '$keyPrefix-allow', allow, () => close(true)),
              ),
            ],
          ),
        ),
      ) ==
      true;
}
