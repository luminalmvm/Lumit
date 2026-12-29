import 'dart:io';

import 'package:flutter/gestures.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/shell/interpret_footage_frb.dart';
import 'package:lumit_flutter/src/rust/api/interpret.dart';
import 'package:lumit_flutter/widgets/controls.dart';

import 'frb_test_support.dart';

const _frame = [
  0x21, 0xf9, 4, 0, 10, 0, 0, 0,
  0x2c, 0, 0, 0, 0, 1, 0, 1, 0, 0, 2, 2, 0x44, 1, 0,
];
final _gif = [
  ...'GIF89a'.codeUnits, 1, 0, 1, 0, 0x80, 0, 0, 0, 0, 0, 255, 255, 255,
  ..._frame, ..._frame, ..._frame, 0x3b,
];

void main() {
  setUpAll(initEngineForTests);

  testWidgets('a typed rate and shape come back, and Escape undoes a drag',
      (tester) async {
    tester.view.physicalSize = const Size(1000, 800);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.reset);
    final p = freshProject();
    final dir = Directory.systemTemp.createTempSync('lumit-interpret');
    addTearDown(() => dir.deleteSync(recursive: true));
    final clip = p.state.project!.importFootage(
        path: (File('${dir.path}/clip.gif')..writeAsBytesSync(_gif)).path);

    await tester.pumpWidget(hostPanel(
      child: Builder(
        builder: (context) => GestureDetector(
          key: const ValueKey('open'),
          behavior: HitTestBehavior.opaque,
          onTap: () => showInterpretFootageFrb(
              context: context, items: [clip], subject: 'clip.gif'),
          child: const SizedBox(width: 200, height: 40),
        ),
      ),
      state: p.state,
      uiState: p.uiState,
      size: const Size(1000, 800),
    ));

    Finder box(String id) => find.byKey(ValueKey('interpret-$id'));
    Finder reads(String id, String text) =>
        find.descendant(of: box(id), matching: find.text(text));
    Future<void> open() async {
      await tester.tap(find.byKey(const ValueKey('open')));
      await settleFrb(tester,
          maxRounds: coldWorkerRounds,
          until: () => box('fps').evaluate().isNotEmpty);
      await tester.pumpAndSettle();
    }

    Future<void> type(String id, String text) async {
      await tester.tapAt(tester.getTopLeft(box(id)) + const Offset(12, 10),
          kind: PointerDeviceKind.mouse);
      await tester.pumpAndSettle();
      await tester.enterText(
          find.descendant(of: box(id), matching: find.byType(EditableText)),
          text);
      await tester.pump();
      await tester.tap(box('title-strip'), kind: PointerDeviceKind.mouse);
      await tester.pumpAndSettle();
    }

    Future<BridgeInterpretation> apply() async {
      await tester.tap(box('apply'));
      await tester.pumpAndSettle();
      expect(box('fps'), findsNothing);
      return (await tester.runAsync(clip.interpretation))!.now;
    }

    await open();
    expect(reads('fps', 'From file'), findsOneWidget);
    await type('fps', '12.5');
    expect(reads('fps', '12.5'), findsOneWidget);
    await type('shape', '10/11');
    expect(reads('shape', '0.91'), findsOneWidget);

    for (final id in ['shape', 'loops', 'fps']) {
      num value() => tester
          .widget<DragValueField>(find.descendant(
              of: box(id), matching: find.byType(DragValueField), matchRoot: true))
          .value;
      final before = value();
      final drag = await tester.startGesture(
          tester.getTopLeft(box(id)) + const Offset(12, 10),
          kind: PointerDeviceKind.mouse);
      for (var i = 0; i < 6; i++) {
        await drag.moveBy(const Offset(8, 0));
        await tester.pump(const Duration(milliseconds: 50));
      }
      expect(value(), greaterThan(before), reason: '$id follows the drag');
      await tester.sendKeyEvent(LogicalKeyboardKey.escape);
      await tester.pumpAndSettle();
      await drag.up();
      await tester.pumpAndSettle();
      expect(value(), before, reason: '$id is put back');
    }

    var now = await apply();
    expect((now.fpsNum, now.fpsDen), (25, 2));
    expect((now.pixelAspectNum, now.pixelAspectDen), (10, 11));
    expect(now.loops, 1);

    await open();
    expect(reads('fps', '12.5'), findsOneWidget);
    expect(reads('shape', '0.91'), findsOneWidget);
    await type('fps', '');
    expect(reads('fps', 'From file'), findsOneWidget);
    now = await apply();
    expect(now.fpsNum, 0);
    expect((now.pixelAspectNum, now.pixelAspectDen), (10, 11));
  }, skip: !engineAvailable);
}
