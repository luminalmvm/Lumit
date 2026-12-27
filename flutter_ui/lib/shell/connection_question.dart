import 'package:flutter/widgets.dart';

import '../l10n/strings.dart';
import '../src/rust/api/connections.dart';
import '../widgets/controls.dart';
import 'question_window.dart';

String computerLabel(String name) {
  String isolate(String part) => '\u2066$part\u2069';
  return isolate(name.split(r'\').map(isolate).join(r'\'));
}

Future<bool> askConnection(
    BuildContext context, BridgeConnection request) async {
  if (!context.mounted) return false;
  final title = l10n.connectToComputer(computerLabel(request.location));
  return await showLumitModal<bool>(
        context: context,
        builder: (close) => Semantics(
          scopesRoute: true,
          namesRoute: true,
          explicitChildNodes: true,
          label: title,
          child: QuestionWindow(
            title: title,
            wrapTitle: true,
            body: l10n.connectionFiles(request.count),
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
