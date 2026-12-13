import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/src/rust/api/project.dart';
import 'package:provider/provider.dart';

import '../l10n/strings.dart';
import '../widgets/controls.dart';
import 'question_window.dart';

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
      content: Row(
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
      actions: [
        questionPlain(
            'ai-import-cancel', l10n.cancel, () => widget.onChoose(null)),
        questionFilled(
            'ai-import-go', l10n.aiImportGo, () => widget.onChoose(how)),
      ],
    );
  }
}
