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
  if (!context.mounted) return false;
  final t = ThemeScope.of(context).theme;
  final location = computerLabel(request.location);
  final text = l10n.connectionFiles(request.count, location);
  final at = text.indexOf(location);
  return await showLumitModal<bool>(
        context: context,
        builder: (close) => Semantics(
          scopesRoute: true,
          namesRoute: true,
          liveRegion: true,
          explicitChildNodes: true,
          label: '${l10n.connectToDrive}\n$text',
          child: QuestionWindow(
            title: l10n.connectToDrive,
            content: Text.rich(
              TextSpan(children: [
                TextSpan(text: text.substring(0, at)),
                TextSpan(
                    text: location, style: TextStyle(color: t.textPrimary)),
                TextSpan(text: text.substring(at + location.length)),
              ]),
              style: t.body.copyWith(color: t.textSecondary, height: 1.4),
            ),
            keyPrefix: 'connection',
            onClose: () => close(false),
            stacked: MediaQuery.sizeOf(context).width < 320,
            actions: [
              Semantics(
                button: true,
                child: questionFilled('connection-later', l10n.connectionNotNow,
                    () => close(false)),
              ),
              Semantics(
                button: true,
                child: questionPlain('connection-allow', l10n.connectionAllow,
                    () => close(true)),
              ),
            ],
          ),
        ),
      ) ==
      true;
}
