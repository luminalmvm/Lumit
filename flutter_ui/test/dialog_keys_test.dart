
import 'package:flutter/material.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/panels/preset_save.dart';
import 'package:lumit_flutter/panels/transcript_windows.dart';
import 'package:lumit_flutter/shell/dialog_frame.dart';
import 'package:lumit_flutter/shell/number_dialog_frb.dart';
import 'package:lumit_flutter/state/app_state.dart';
import 'package:lumit_flutter/state/workspace.dart';
import 'package:lumit_flutter/theme/theme.dart';
import 'package:lumit_flutter/widgets/controls.dart';
import 'package:provider/provider.dart';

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

  testWidgets('a dialog taller than the window keeps its buttons in reach',
      (tester) async {
    await tester.pumpWidget(host(const DialogFrame(width: 300, children: [
      SizedBox(height: 40, child: Text('title')),
      SizedBox(height: 900),
      SizedBox(height: 40, child: Text('Apply')),
    ])));
    expect(tester.takeException(), isNull);
    expect(tester.getRect(find.text('Apply')).bottom, lessThanOrEqualTo(600));
  });

  testWidgets('a fold with no reading column shows its whole name',
      (tester) async {
    await tester.pumpWidget(host(SizedBox(
      width: 420,
      child: dialogFold(LumitTheme.dark(),
          title: 'Gaussian blur',
          open: false,
          onToggle: () {},
          reading: '0/4',
          rows: const []),
    )));
    final name = tester.renderObject<RenderParagraph>(find.text('Gaussian blur'));
    expect(name.didExceedMaxLines, isFalse);
    expect(name.size.width, greaterThanOrEqualTo(name.getMaxIntrinsicWidth(99)));
    expect(tester.getRect(find.text('0/4')).right, closeTo(610, 40));
  });

  testWidgets('an autofocused button is pressed by Enter', (tester) async {
    var pressed = 0;
    await tester.pumpWidget(host(HouseButton(
      autofocus: true,
      primary: true,
      onPressed: () => pressed++,
      child: const Text('OK'),
    )));
    await tester.pump();
    await tester.sendKeyEvent(LogicalKeyboardKey.enter);
    expect(pressed, 1, reason: 'Enter presses the focused default button');
    await tester.sendKeyEvent(LogicalKeyboardKey.space);
    expect(pressed, 2, reason: 'Space presses it too');
  });

  testWidgets('a value box opens its editor with the text selected',
      (tester) async {
    num value = 42;
    await tester.pumpWidget(host(DragValueField(
      value: value,
      min: 0,
      max: 100,
      onChanged: (v) => value = v,
    )));

    await tester.tap(find.byType(DragValueField));
    await tester.pump();
    final editable = tester.widget<EditableText>(find.byType(EditableText));
    expect(editable.controller.text, '42');
    expect(editable.controller.selection.baseOffset, 0);
    expect(editable.controller.selection.extentOffset, 2,
        reason: 'the value opens selected, so typing replaces it');

    await tester.enterText(find.byType(EditableText), '55');
    await tester.testTextInput.receiveAction(TextInputAction.done);
    await tester.pump();
    expect(value, 55);

    await tester.tap(find.byType(DragValueField));
    await tester.pump();
    await tester.enterText(find.byType(EditableText), '99');
    await tester.sendKeyEvent(LogicalKeyboardKey.escape);
    await tester.pumpAndSettle();
    expect(find.byType(EditableText), findsNothing,
        reason: 'Escape closes the editor');
    expect(value, 55, reason: 'and the field keeps the value it had');
  });

  testWidgets('a preset with no name of its own takes a typed one',
      (tester) async {
    Future<String?>? asked;
    await tester.pumpWidget(host(Builder(
      builder: (context) => HouseButton(
        onPressed: () =>
            asked = askPresetName(context, Workspace(), ''),
        child: const Text('Ask'),
      ),
    )));
    await tester.tap(find.text('Ask'));
    await tester.pumpAndSettle();
    expect(
        tester
            .widget<EditableText>(find.byType(EditableText))
            .focusNode
            .hasFocus,
        isTrue,
        reason: 'the name is ready to type');
    await tester.enterText(find.byType(EditableText), 'Embers');
    await tester.pump();
    await tester.tap(find.byKey(const ValueKey('preset-save-ok')));
    await tester.pumpAndSettle();
    expect(await asked, 'Embers');
  });

  testWidgets('the slider brackets a drag with start and end', (tester) async {
    final events = <String>[];
    await tester.pumpWidget(host(HouseSlider(
      value: 0.5,
      min: 0,
      max: 1,
      width: 100,
      onChanged: (_) => events.add('commit'),
      onChangeLive: (_) => events.add('live'),
      onChangeStart: () => events.add('start'),
      onChangeEnd: () => events.add('end'),
    )));
    final centre = tester.getCenter(find.byType(HouseSlider).first);
    final gesture = await tester.startGesture(centre);
    await gesture.moveBy(const Offset(20, 0));
    await gesture.moveBy(const Offset(10, 0));
    await gesture.up();
    await tester.pump();
    expect(events.first, 'start');
    expect(events.last, 'end');
    expect(events.where((e) => e == 'live').length, greaterThanOrEqualTo(1));
  });

  testWidgets('a typed script can be assembled', (tester) async {
    late BuildContext ctx;
    await tester.pumpWidget(MaterialApp(
      home: ThemeScope(
        theme: LumitTheme.dark(),
        animationLevel: AnimationLevel.none,
        showTooltips: false,
        child: Overlay(initialEntries: [
          OverlayEntry(builder: (c) {
            ctx = c;
            return const SizedBox.expand();
          }),
        ]),
      ),
    ));
    TranscriptAssembleChoice? choice;
    askTranscriptAssemble(
      ctx,
      openScript: () async => null,
      hasSelectedItems: false,
      hasComposition: false,
    ).then((v) => choice = v);
    await tester.pumpAndSettle();
    await tester.enterText(
        find.byKey(const ValueKey('transcript-assemble-script')), 'one line');
    await tester.pump();
    await tester.tap(find.byKey(const ValueKey('transcript-assemble-go')));
    await tester.pumpAndSettle();
    expect(choice?.script, 'one line');
  });

  testWidgets('Enter in a number dialogue takes the number just typed',
      (tester) async {
    late BuildContext ctx;
    await tester.pumpWidget(ChangeNotifierProvider(
      create: (_) => LumitState(),
      child: host(Builder(builder: (c) {
        ctx = c;
        return const SizedBox();
      })),
    ));
    double? answer;
    askNumberFrb(context: ctx, title: 'Opacity', value: 5)
        .then((v) => answer = v);
    await tester.pump();
    await tester.pump();
    await tester.tap(find.byKey(const ValueKey('number-value')));
    await tester.pump();
    await tester.enterText(find.byType(EditableText), '42');
    await tester.sendKeyEvent(LogicalKeyboardKey.enter);
    await tester.pumpAndSettle();
    expect(answer, 42);
  });
}
