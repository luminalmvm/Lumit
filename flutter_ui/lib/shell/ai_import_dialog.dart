// The question asked when an Illustrator document is imported: Import as
// Layers, Layers and sublayers, Layers, sublayers and groups, or Shapes.
//
// LumitState asks it (`askAiImport`) from the one import path, so the Import
// command, a drop on the Project panel and a pasted file all get it.

import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/src/rust/api/project.dart';
import 'package:provider/provider.dart';

import '../l10n/strings.dart';
import '../widgets/controls.dart';
import 'dialog_frame.dart';
import 'question_window.dart';

/// Give LumitState somewhere to ask. Called once, from the widget that is up
/// for the whole life of the window.
void installAiImportQuestion(BuildContext context) {
  final app = context.read<LumitState>();
  app.askAiImport = () async {
    if (!context.mounted) return BridgeAiImport.layers;
    return showLumitModal<BridgeAiImport>(
      context: context,
      builder: (close) => AiImportDialog(onChoose: close),
    );
  };
}

String aiImportLabel(BridgeAiImport how) => switch (how) {
      BridgeAiImport.layers => l10n.aiImportLayers,
      BridgeAiImport.layersAndSublayers => l10n.aiImportSublayers,
      BridgeAiImport.layersSublayersAndGroups => l10n.aiImportGroups,
      BridgeAiImport.shapes => l10n.aiImportShapes,
    };

String aiImportHint(BridgeAiImport how) => switch (how) {
      BridgeAiImport.layers => l10n.aiImportLayersHint,
      BridgeAiImport.layersAndSublayers => l10n.aiImportSublayersHint,
      BridgeAiImport.layersSublayersAndGroups => l10n.aiImportGroupsHint,
      BridgeAiImport.shapes => l10n.aiImportShapesHint,
    };

/// Import as, with what the chosen way does under it, starting on Layers and
/// sublayers. Import answers the choice, and Cancel, Escape and a click
/// outside answer null.
class AiImportDialog extends StatefulWidget {
  final ValueChanged<BridgeAiImport?> onChoose;

  const AiImportDialog({super.key, required this.onChoose});

  @override
  State<AiImportDialog> createState() => _AiImportDialogState();
}

class _AiImportDialogState extends State<AiImportDialog> {
  BridgeAiImport how = BridgeAiImport.layersAndSublayers;

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    return QuestionWindow(
      title: l10n.aiImportTitle,
      keyPrefix: 'ai-import',
      width: 420,
      onClose: () => widget.onChoose(null),
      content: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        mainAxisSize: MainAxisSize.min,
        children: [
          Row(
            children: [
              Text(l10n.aiImportAs, style: t.body),
              const SizedBox(width: 12),
              Expanded(
                child: BareDropdown<BridgeAiImport>(
                  key: const ValueKey<String>('ai-import-as'),
                  value: how,
                  options: BridgeAiImport.values,
                  label: aiImportLabel,
                  onChanged: (next) => setState(() => how = next),
                ),
              ),
            ],
          ),
          const SizedBox(height: dialogPadding),
          Text(
            aiImportHint(how),
            style: t.body.copyWith(color: t.textSecondary, height: 1.4),
          ),
        ],
      ),
      actions: [
        questionPlain(
            'ai-import-cancel', l10n.cancel, () => widget.onChoose(null)),
        questionFilled(
            'ai-import-go', l10n.aiImportGo, () => widget.onChoose(how)),
      ],
    );
  }
}
