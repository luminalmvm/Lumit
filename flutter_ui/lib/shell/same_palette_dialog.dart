import 'package:flutter/widgets.dart';

import '../l10n/strings.dart';
import '../state/palettes.dart';
import '../widgets/controls.dart';
import 'question_window.dart';

Future<SamePalette?> askSamePalette(BuildContext context, String name) =>
    showLumitModal<SamePalette>(
      context: context,
      builder: (close) => QuestionWindow(
        title: l10n.presetReplace(name),
        keyPrefix: 'same-palette',
        onClose: () => close(null),
        actions: [
          questionPlain('same-palette-replace', l10n.gradeLookReplaceYes,
              () => close(SamePalette.replace)),
          questionFilled('same-palette-both', l10n.libraryKeepBoth,
              () => close(SamePalette.keepBoth)),
        ],
      ),
    );
