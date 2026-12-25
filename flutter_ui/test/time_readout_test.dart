// The clock readouts: a fixed slot, a click that types, a clamp at
// both ends of the composition, and a drag for the rows that had one.
//
// The width test is the point of the widget: a readout whose box changes size
// as it counts is what moved the Timeline's search field through every second
// of playback.

import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/state/timecode.dart';
import 'package:lumit_flutter/theme/theme.dart';
import 'package:lumit_flutter/widgets/controls.dart';
import 'package:lumit_flutter/widgets/playhead_clock.dart';
import 'package:lumit_flutter/widgets/time_readout.dart';

void main() {
  Widget host(Widget child) => Directionality(
        textDirection: TextDirection.ltr,
        child: ThemeScope(
          theme: LumitTheme.dark(),
          animationLevel: AnimationLevel.none,
          showTooltips: false,
          child: Align(
            alignment: Alignment.topLeft,
            child: Row(mainAxisSize: MainAxisSize.min, children: [child]),
          ),
        ),
      );

  Widget clock(
    int frame, {
    required ValueChanged<int> onCommit,
    int maxFrame = 300,
    int minFrame = 0,
    bool draggable = false,
    ValueChanged<int>? onDragLive,
  }) =>
      TimeReadout(
        key: const ValueKey('clock'),
        frame: frame,
        format: (f) => timecodeOfRate(f, 24, 1),
        parse: (text) => framesOfTimecode(text, 24, 1),
        widthChars: timecodeChars(24, 1),
        style: LumitTheme.dark().mono,
        onCommit: onCommit,
        minFrame: minFrame,
        maxFrame: maxFrame,
        draggable: draggable,
        onDragLive: onDragLive,
      );

  testWidgets('clicking types a time, in the format it was showing',
      (tester) async {
    int? committed;
    await tester.pumpWidget(host(clock(0, onCommit: (f) => committed = f)));

    await tester.tap(find.byKey(const ValueKey('clock')));
    await tester.pump();
    expect(find.byType(EditableText), findsOneWidget,
        reason: 'the readout became a field');

    await tester.enterText(find.byType(EditableText), '00:00:02:00');
    await tester.testTextInput.receiveAction(TextInputAction.done);
    await tester.pump();
    expect(committed, 48, reason: 'two seconds at 24 fps');
  });

  testWidgets('a time outside the composition lands on the nearest end',
      (tester) async {
    final asked = <int>[];
    await tester
        .pumpWidget(host(clock(0, onCommit: asked.add, maxFrame: 120)));

    await tester.tap(find.byKey(const ValueKey('clock')));
    await tester.pump();
    await tester.enterText(find.byType(EditableText), '01:00:00:00');
    await tester.testTextInput.receiveAction(TextInputAction.done);
    await tester.pump();
    expect(asked, [120], reason: 'past the end is the end, not an error');
  });

  testWidgets('a drag commits once, and leaving the box keeps what was typed',
      (tester) async {
    final kept = <int>[];
    await tester.pumpWidget(
        host(clock(10, onCommit: kept.add, draggable: true)));
    final box = find.byKey(const ValueKey('clock'));
    final drag = await tester.startGesture(tester.getCenter(box));
    for (var i = 0; i < 6; i++) {
      await drag.moveBy(const Offset(12, 0));
      await tester.pump();
    }
    expect(kept, isEmpty);
    expect(find.text(timecodeOfRate(10, 24, 1)), findsNothing);
    await drag.up();
    await tester.pump();
    expect(kept, hasLength(1));

    await tester.tap(box);
    await tester.pump();
    await tester.enterText(find.byType(EditableText), '00:00:02:00');
    FocusManager.instance.primaryFocus!.unfocus();
    await tester.pump();
    expect(kept.last, 48);
  });

  group('a clock keeps its shape while it is typed into', () {
    int? went;
    late EditableTextState field;

    Future<void> open(WidgetTester tester,
        {int maxFrame = 1499, bool inFrames = false}) async {
      went = null;
      await tester.pumpWidget(TapRegionSurface(
        child: Listener(
          behavior: HitTestBehavior.opaque,
          child: host(playheadClock(
            key: const ValueKey('clock'),
            frame: 312,
            startFrame: 0,
            lastFrame: maxFrame,
            fpsNum: 25,
            fpsDen: 1,
            inFrames: inFrames,
            style: LumitTheme.dark().mono,
            onCommit: (f) => went = f,
            tooltip: '',
          )),
        ),
      ));
      await tester.tap(find.byKey(const ValueKey('clock')));
      await tester.pump();
      field = tester.state(find.byType(EditableText));
    }

    String text() => field.textEditingValue.text;
    int cursor() => field.textEditingValue.selection.extentOffset;
    void at(int offset) => field.userUpdateTextEditingValue(
        field.textEditingValue
            .copyWith(selection: TextSelection.collapsed(offset: offset)),
        SelectionChangedCause.tap);
    void type(WidgetTester tester, String typed) {
      for (final c in typed.characters) {
        final was = field.textEditingValue;
        tester.testTextInput.updateEditingValue(TextEditingValue(
          text: was.selection.textBefore(was.text) +
              c +
              was.selection.textAfter(was.text),
          selection: TextSelection.collapsed(offset: was.selection.start + 1),
        ));
      }
    }

    void backspace() => Actions.invoke(
        primaryFocus!.context!, const DeleteCharacterIntent(forward: false));
    Future<void> enter(WidgetTester tester) async {
      await tester.testTextInput.receiveAction(TextInputAction.done);
      await tester.pump();
    }

    testWidgets('digits push in from the right and Backspace takes them out',
        (tester) async {
      await open(tester);
      expect(text(), '00:00:12:12');
      type(tester, '2');
      expect(text(), '00:00:00:02', reason: 'the first digit starts afresh');
      type(tester, '000');
      expect(text(), '00:00:20:00');
      backspace();
      expect(text(), '00:00:02:00');
      type(tester, '0');
      await enter(tester);
      expect(went, 500);
    });

    testWidgets('a cursor part-way along works from there leftwards',
        (tester) async {
      await open(tester);
      type(tester, '2000');
      at(8);
      type(tester, '5');
      expect(text(), '00:02:05:00');
      expect(cursor(), 8);
      backspace();
      expect(text(), '00:00:20:00');
      expect(cursor(), 8);
    });

    testWidgets('with only 0s on its left Backspace clears to the right',
        (tester) async {
      await open(tester);
      type(tester, '123456');
      expect(text(), '00:12:34:56');
      at(3);
      backspace();
      expect(text(), '00:02:34:56');
      expect(cursor(), 4);
      backspace();
      expect(text(), '00:00:34:56');
      expect(cursor(), 5);
      backspace();
      expect(text(), '00:00:04:56');
      expect(cursor(), 7);
      for (var i = 0; i < 5; i++) {
        backspace();
      }
      expect(text(), '00:00:00:00');
      expect(cursor(), 11);
    });

    testWidgets('a full clock takes no more, and letters are left out',
        (tester) async {
      await open(tester, maxFrame: 8999999);
      type(tester, '123456789');
      expect(text(), '12:34:56:78');
      type(tester, 'x');
      expect(text(), '12:34:56:78');
    });

    testWidgets('a pasted time and a time past the end', (tester) async {
      await open(tester);
      await tester.enterText(find.byType(EditableText), '0:20.00');
      expect(text(), '00:00:20:00');
      await open(tester);
      type(tester, '9000');
      await enter(tester);
      expect(went, 1499);
    });

    for (final inFrames in [false, true]) {
      testWidgets('only Enter moves the time, in frames: $inFrames',
          (tester) async {
        final before = inFrames ? '312' : '00:00:12:12';
        await open(tester, inFrames: inFrames);
        type(tester, '20');
        expect(went, isNull, reason: 'typing moves nothing');
        await tester.sendKeyEvent(LogicalKeyboardKey.escape);
        await tester.pump();
        expect(find.byType(EditableText), findsNothing);
        expect(find.text(before), findsOneWidget);
        expect(went, isNull);

        await open(tester, inFrames: inFrames);
        type(tester, '20');
        await tester.pump();
        await tester.tapAt(const Offset(700, 500));
        await tester.pump();
        expect(find.byType(EditableText), findsNothing);
        expect(find.text(before), findsOneWidget);
        expect(went, isNull, reason: 'clicking away is not Enter');
      });
    }

    testWidgets('Tab leaves the time where it was', (tester) async {
      went = null;
      await tester.pumpWidget(WidgetsApp(
        color: const Color(0xFF000000),
        builder: (_, __) => host(Row(children: [
          playheadClock(
            key: const ValueKey('clock'),
            frame: 312,
            startFrame: 0,
            lastFrame: 1499,
            fpsNum: 25,
            fpsDen: 1,
            inFrames: false,
            style: LumitTheme.dark().mono,
            onCommit: (f) => went = f,
            tooltip: '',
          ),
          const Focus(child: SizedBox(width: 20, height: 20)),
        ])),
      ));
      await tester.tap(find.byKey(const ValueKey('clock')));
      await tester.pump();
      field = tester.state(find.byType(EditableText));
      type(tester, '20');
      tester.binding
          .handleAppLifecycleStateChanged(AppLifecycleState.inactive);
      await tester.pump();
      tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.resumed);
      await tester.pump();
      expect(field.mounted, isTrue, reason: 'another app was in front');
      expect(text(), '00:00:00:20');
      await tester.sendKeyEvent(LogicalKeyboardKey.tab);
      await tester.pump();
      expect(find.byType(EditableText), findsNothing);
      expect(find.text('00:00:12:12'), findsOneWidget);
      expect(went, isNull);
    });

    testWidgets('in frames it types as a number', (tester) async {
      await open(tester, inFrames: true);
      expect(text(), '312');
      type(tester, '20');
      expect(text(), '20');
      await enter(tester);
      expect(went, 20);
    });
  });
}
