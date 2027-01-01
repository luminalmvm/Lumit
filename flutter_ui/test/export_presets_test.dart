import 'package:flutter/gestures.dart' show PointerDeviceKind;
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/shell/export_presets.dart';
import 'package:lumit_flutter/src/rust/api/export.dart';
import 'package:lumit_flutter/theme/theme.dart';
import 'package:lumit_flutter/widgets/controls.dart';

void main() {
  BridgeExportPresetEntry preset(String name, BridgePresetGroup group,
          [String note = '']) =>
      BridgeExportPresetEntry(
          name: name,
          group: group,
          note: note,
          width: 0,
          height: 0,
          soundOnly: name == 'Sound only',
          silent: false);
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

  Future<List<FocusNode>> dialogue(WidgetTester tester) async {
    final fields = [FocusNode(), FocusNode()];
    final words = [TextEditingController(), TextEditingController()];
    for (final held in [...fields, ...words]) {
      addTearDown(held.dispose);
    }
    await tester.pumpWidget(WidgetsApp(
      color: const Color(0xFF000000),
      builder: (_, __) => ThemeScope(
        theme: LumitTheme.dark(),
        animationLevel: AnimationLevel.none,
        showTooltips: false,
        child: Overlay(initialEntries: [
          OverlayEntry(
            builder: (_) => FocusScope(
              autofocus: true,
              child: Column(children: [
                HouseTextField(controller: words[0], focusNode: fields[0]),
                BareDropdown<String>(
                  value: 'YouTube',
                  options: ['', for (final p in presets) p.name],
                  label: (name) => name.isEmpty ? 'Custom' : name,
                  group: presets.heading,
                  aside: presets.beside,
                  words: presets.words,
                  disabledReason: (name) =>
                      presets.reason(name, silent: true),
                  onChanged: (name) => picked = name,
                ),
                HouseTextField(controller: words[1], focusNode: fields[1]),
              ]),
            ),
          ),
        ]),
      ),
    ));
    fields[0].requestFocus();
    await tester.pumpAndSettle();
    return fields;
  }

  Future<void> open(WidgetTester tester) async {
    picked = null;
    await tester.tap(find.byType(BareDropdown<String>));
    await tester.pumpAndSettle();
  }

  Future<void> press(WidgetTester tester, LogicalKeyboardKey key) async {
    await tester.sendKeyEvent(key);
    await tester.pumpAndSettle();
  }

  testWidgets('a preset is found by a service, a format or a file ending',
      (tester) async {
    await dialogue(tester);

    Future<String?> found(String words) async {
      await open(tester);
      tester.testTextInput.enterText(words);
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

  testWidgets('an open list has the keyboard and hands it back',
      (tester) async {
    final fields = await dialogue(tester);
    final dialog = FocusScope.of(fields[0].context!);
    FocusNode? holds() => FocusManager.instance.primaryFocus;
    final search = find.byType(EditableText).last;
    bool typing() =>
        tester.widget<EditableText>(search).focusNode.hasPrimaryFocus;

    await open(tester);
    expect(typing(), isTrue);
    await press(tester, LogicalKeyboardKey.arrowDown);
    await press(tester, LogicalKeyboardKey.arrowDown);
    expect(typing(), isTrue);
    await press(tester, LogicalKeyboardKey.enter);
    expect(picked, 'Client review');
    expect(holds(), dialog);

    await open(tester);
    await press(tester, LogicalKeyboardKey.escape);
    expect(picked, isNull);
    expect(find.text('Client review'), findsNothing);
    expect(holds(), dialog);

    await open(tester);
    final box = tester.state(search);
    tester.testTextInput.enterText('mov');
    await tester.pumpAndSettle();
    expect(tester.state(search), box);
    final mouse = await tester.createGesture(kind: PointerDeviceKind.mouse);
    await mouse.addPointer(location: Offset.zero);
    addTearDown(mouse.removePointer);
    await mouse.moveTo(tester.getCenter(find.text('Transparent')));
    await tester.pumpAndSettle();
    await mouse.moveTo(Offset.zero);
    await tester.pumpAndSettle();
    await press(tester, LogicalKeyboardKey.enter);
    expect(picked, 'Transparent');

    await open(tester);
    await tester.tap(find.text('Transparent'));
    await tester.pumpAndSettle();
    expect(picked, 'Transparent');
    await press(tester, LogicalKeyboardKey.tab);
    expect(holds()?.nearestScope, dialog);
  });
}
