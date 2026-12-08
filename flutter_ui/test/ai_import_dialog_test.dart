import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/l10n/strings.dart';
import 'package:lumit_flutter/shell/ai_import_dialog.dart';
import 'package:lumit_flutter/src/rust/api/project.dart';
import 'package:lumit_flutter/theme/theme.dart';
import 'package:lumit_flutter/widgets/controls.dart';

void main() {
  Widget host(Widget child) => Directionality(
        textDirection: TextDirection.ltr,
        child: ThemeScope(
          theme: LumitTheme.dark(),
          animationLevel: AnimationLevel.none,
          showTooltips: false,
          child: Overlay(
            initialEntries: [
              OverlayEntry(builder: (_) => Center(child: child)),
            ],
          ),
        ),
      );

  testWidgets('Import as starts on Layers and sublayers and says what it does',
      (tester) async {
    final answers = <BridgeAiImport?>[];
    await tester.pumpWidget(host(AiImportDialog(onChoose: answers.add)));
    expect(find.text(l10n.aiImportAs), findsOneWidget);
    expect(find.text(l10n.aiImportSublayersHint), findsOneWidget);

    await tester.tap(find.byKey(const ValueKey<String>('ai-import-go')));
    await tester.tap(find.byKey(const ValueKey<String>('ai-import-cancel')));
    expect(answers, [BridgeAiImport.layersAndSublayers, null]);
  });

  test('every way has its own name and line', () {
    final names = BridgeAiImport.values.map(aiImportLabel).toSet();
    final hints = BridgeAiImport.values.map(aiImportHint).toSet();
    expect(names, {
      'Layers',
      'Layers and sublayers',
      'Layers, sublayers and groups',
      'Shapes',
    });
    expect(hints.length, 4);
  });
}
