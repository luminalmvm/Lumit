
import 'dart:io';

import 'package:flutter/gestures.dart' show kDoubleTapTimeout;
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/widgets/controls.dart';

import 'frb_test_support.dart';

void main() {
  setUpAll(initEngineForTests);

  Future<({LumitState state, LumitUiState uiState})> mount(
      WidgetTester tester) async {
    tester.view.physicalSize = const Size(1800, 1100);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.reset);
    final p = freshProject();
    p.uiState.setSelectedComp(p.state.project!.newComposition(name: 'Scene'));
    await tester.pumpWidget(LumitAppNew(p.state, p.uiState, welcome: false));
    await tester.pump(const Duration(seconds: 3));
    await tester.pump();
    return p;
  }

  Future<void> press(WidgetTester tester, LogicalKeyboardKey key) async {
    await tester.sendKeyEvent(key);
    await tester.pump();
    await tester.pump();
  }

  FocusNode? focused(WidgetTester tester) =>
      tester.binding.focusManager.primaryFocus;

  testWidgets('Tab with nothing focused leaves the menu bar alone',
      (tester) async {
    final p = await mount(tester);
    expect(focused(tester), isNot(isA<ControlFocusNode>()));

    await press(tester, LogicalKeyboardKey.tab);
    await press(tester, LogicalKeyboardKey.escape);
    expect(focused(tester), isNot(isA<ControlFocusNode>()),
        reason: 'no control took the focus');

    var played = 0;
    p.uiState.playing.addListener(() => played++);
    await press(tester, LogicalKeyboardKey.space);
    expect(played, 1, reason: 'the shortcuts still answer');
  });

  testWidgets('Tab moves on from a focused control', (tester) async {
    await mount(tester);
    tester
        .widgetList<Focus>(find.descendant(
            of: find.byKey(const ValueKey<String>('menu-File')),
            matching: find.byType(Focus)))
        .map((focus) => focus.focusNode)
        .whereType<ControlFocusNode>()
        .first
        .requestFocus();
    await tester.pump();
    final first = focused(tester);
    expect(first, isA<ControlFocusNode>());

    await press(tester, LogicalKeyboardKey.tab);
    expect(focused(tester), isA<ControlFocusNode>());
    expect(focused(tester), isNot(first));
  });

  testWidgets('Tab, Save and quitting keep what is being typed',
      (tester) async {
    final p = await mount(tester);
    final layer = p.uiState.selectedComp!.addTextLayer();
    final id = layer.internallayerId;
    p.uiState.setSelection([layer]);
    p.uiState.selectedProperties.value = ['$id/transform/positionX'];
    p.uiState.model.refresh();
    await tester.pumpAndSettle();
    final dir = Directory.systemTemp.createTempSync('lumit-typing');
    addTearDown(() => dir.deleteSync(recursive: true));
    await tester.runAsync(
        () => p.state.project!.save(path: '${dir.path}/typing.lum'));

    Future<void> rename(String name) async {
      await tester.tap(find.byKey(ValueKey<String>('tl-name-$id')));
      await tester.pump(kDoubleTapTimeout);
      await press(tester, LogicalKeyboardKey.enter);
      await tester.enterText(
          find.byKey(ValueKey<String>('tl-rename-$id')), name);
      await tester.pump();
    }

    await rename('By Tab');
    await press(tester, LogicalKeyboardKey.tab);
    expect(layer.getInfo().name, 'By Tab');
    focused(tester)?.unfocus();
    await tester.pumpAndSettle();

    await rename('By Save');
    await tester.sendKeyDownEvent(LogicalKeyboardKey.controlLeft);
    await press(tester, LogicalKeyboardKey.keyS);
    await tester.sendKeyUpEvent(LogicalKeyboardKey.controlLeft);
    await settleFrb(tester, until: () => !p.state.project!.isDirty());
    expect(layer.getInfo().name, 'By Save');
    expect(p.state.project!.isDirty(), isFalse);

    p.uiState.selectedProperties.value = ['$id/transform/positionX'];
    await tester.pumpAndSettle();
    await tester.tap(find.text('Animation').first);
    await tester.pumpAndSettle();
    await tester.tap(find.text('Add expression').first);
    await tester.pumpAndSettle();
    await tester.enterText(
        find.descendant(
            of: find.byKey(const ValueKey('expression-editor-text')),
            matching: find.byType(EditableText)),
        'time * 2');
    await tester.pump();
    expect(p.state.unsavedNeedsAsking, isTrue);
    expect(layer.getTransform().positionX,
        isA<BridgeScalar_Expression>().having((e) => e.field0, 'code', 'time * 2'));
    p.uiState.workspace.flushSession();
  });
}
