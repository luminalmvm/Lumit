import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/shell/export_presets.dart';
import 'package:lumit_flutter/src/rust/api/export.dart';
import 'package:lumit_flutter/theme/theme.dart';
import 'package:lumit_flutter/widgets/controls.dart';

void main() {
  testWidgets('a preset is found by a service, a format or a file ending',
      (tester) async {
    BridgeExportPresetEntry preset(String name, BridgePresetGroup group,
            [String note = '']) =>
        BridgeExportPresetEntry(
            name: name,
            group: group,
            note: note,
            width: 0,
            height: 0,
            soundOnly: name == 'Sound only');
    final presets = [
      preset('Client review', BridgePresetGroup.own),
      preset('ProRes 422 HQ', BridgePresetGroup.edit),
      preset('Transparent', BridgePresetGroup.edit, 'ProRes 4444'),
      preset('OpenEXR images', BridgePresetGroup.edit),
      preset('Sound only', BridgePresetGroup.edit, 'WAV'),
      preset('YouTube', BridgePresetGroup.post),
      preset('Vertical', BridgePresetGroup.post),
      preset('LED wall', BridgePresetGroup.live, 'HAP Q'),
    ];
    String? picked;
    await tester.pumpWidget(Directionality(
      textDirection: TextDirection.ltr,
      child: ThemeScope(
        theme: LumitTheme.dark(),
        animationLevel: AnimationLevel.none,
        showTooltips: false,
        child: Overlay(initialEntries: [
          OverlayEntry(
            builder: (_) => Center(
              child: BareDropdown<String>(
                value: 'YouTube',
                options: ['', for (final p in presets) p.name],
                label: (name) => name.isEmpty ? 'Custom' : name,
                group: presets.heading,
                aside: presets.beside,
                words: presets.words,
                disabledReason: (name) =>
                    presets.soundOnly(name) ? 'No sound' : null,
                onChanged: (name) => picked = name,
              ),
            ),
          ),
        ]),
      ),
    ));

    Future<String?> found(String words) async {
      picked = null;
      await tester.tap(find.byType(BareDropdown<String>));
      await tester.pumpAndSettle();
      await tester.enterText(find.byType(HouseTextField), words);
      await tester.pumpAndSettle();
      await tester.testTextInput.receiveAction(TextInputAction.done);
      await tester.pumpAndSettle();
      final answer = picked;
      closeLumitPopups();
      await tester.pumpAndSettle();
      return answer;
    }

    for (final (words, name) in [
      ('tik', 'Vertical'),
      ('hap', 'LED wall'),
      ('mov', 'ProRes 422 HQ'),
      ('prores alpha', 'Transparent'),
      ('exr', 'OpenEXR images'),
      ('mp4', 'YouTube'),
      ('x', 'YouTube'),
      ('linkedin', 'YouTube'),
      ('client', 'Client review'),
      ('cust', ''),
      ('wav', null),
      ('nothing', null),
    ]) {
      expect(await found(words), name, reason: words);
    }
  });
}
