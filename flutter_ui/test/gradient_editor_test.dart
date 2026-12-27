import 'dart:io';
import 'dart:math' as math;

import 'package:flutter/gestures.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/panels/gradient_ramp.dart';
import 'package:lumit_flutter/panels/gradient_stops_popover.dart';
import 'package:lumit_flutter/src/rust/api/assets.dart';
import 'package:lumit_flutter/state/saved_gradients.dart';
import 'package:lumit_flutter/state/workspace.dart';
import 'package:lumit_flutter/theme/theme.dart';
import 'package:lumit_flutter/widgets/controls.dart';

BridgeColourRgba _rgb(double r, double g, double b) =>
    BridgeColourRgba(r: r, g: g, b: b, a: 1);

final _two = GradientRamp(
  start: RampStop(position: 0, colour: _rgb(1, 0, 0)),
  end: RampStop(position: 100, colour: _rgb(0, 0, 1)),
);

class _Host extends StatefulWidget {
  final GradientRamp first;
  final bool solidEnds;
  final Alignment at;
  const _Host(this.first,
      {super.key, this.solidEnds = false, this.at = Alignment.topLeft});

  @override
  State<_Host> createState() => _HostState();
}

class _HostState extends State<_Host> {
  late GradientRamp kept = widget.first;
  late GradientRamp shown = widget.first;
  int writes = 0;

  @override
  Widget build(BuildContext context) => Align(
        alignment: widget.at,
        child: RampChip(
          ramp: shown,
          solidEnds: widget.solidEnds,
          edits: RampEdits(
            onPreview: (ramp) => setState(() => shown = ramp),
            onCommit: (ramp) => setState(() {
              shown = kept = ramp;
              writes++;
            }),
            onCancel: () => setState(() => shown = kept),
          ),
        ),
      );
}

const _strip = ValueKey<String>('grad-ramp');

Future<_HostState> _open(WidgetTester tester, GradientRamp ramp,
    {bool solidEnds = false, Alignment at = Alignment.topLeft}) async {
  final key = GlobalKey<_HostState>();
  final theme = LumitTheme.dark();
  await tester.pumpWidget(Directionality(
    textDirection: TextDirection.ltr,
    child: MediaQuery(
      data: const MediaQueryData(size: Size(800, 600)),
      child: ThemeScope(
        theme: theme,
        animationLevel: AnimationLevel.none,
        showTooltips: false,
        child: Localizations(
          locale: const Locale('en'),
          delegates: const [DefaultWidgetsLocalizations.delegate],
          child: TapRegionSurface(
            child: Overlay(initialEntries: [
              OverlayEntry(
                  builder: (_) => _Host(ramp,
                      key: key, solidEnds: solidEnds, at: at)),
            ]),
          ),
        ),
      ),
    ),
  ));
  addTearDown(closeLumitPopups);
  await tester.tap(find.byType(RampChip));
  await tester.pumpAndSettle();
  return key.currentState!;
}

Offset _at(WidgetTester tester, double percent, {double dy = 24}) {
  final box = tester.getRect(find.byKey(_strip));
  return Offset(
      box.left + 26 + (box.width - 52) * percent / 100, box.top + dy);
}

Future<void> _drag(WidgetTester tester, Offset from, Offset to) async {
  final hand = await tester.startGesture(from);
  await hand.moveTo(Offset.lerp(from, to, 0.5)!);
  await tester.pump();
  await hand.moveTo(to);
  await tester.pump();
  await hand.up();
  await tester.pumpAndSettle();
}

void main() {
  testWidgets('a click on the bar adds the colour already there',
      (tester) async {
    final host = await _open(tester, _two);
    await tester.tapAt(_at(tester, 25));
    await tester.pumpAndSettle();
    expect(host.kept.between.single.position, closeTo(25, 0.5));
    expect(host.kept.between.single.colour.r,
        closeTo(_two.at(25).colour.r, 0.02));
    expect(host.writes, 1);
    await tester.tapAt(_at(tester, 25));
    await tester.pumpAndSettle();
    expect(host.writes, 1, reason: 'choosing a stop writes nothing');
  });

  testWidgets('a stop slides, snaps with Shift and comes off when pulled away',
      (tester) async {
    final host = await _open(tester, _two.split(40));
    await _drag(tester, _at(tester, 40), _at(tester, 62));
    expect(host.kept.between.single.position, closeTo(62, 0.3));
    await tester.sendKeyDownEvent(LogicalKeyboardKey.shiftLeft);
    await _drag(tester, _at(tester, 62), _at(tester, 73.5));
    await tester.sendKeyUpEvent(LogicalKeyboardKey.shiftLeft);
    expect(host.kept.between.single.position, 75);
    await _drag(
        tester, _at(tester, 75), _at(tester, 75) + const Offset(0, 90));
    expect(host.kept.between, isEmpty);
    expect(host.writes, 3);
    await _drag(tester, _at(tester, 0), _at(tester, 0) + const Offset(0, 90));
    expect(host.kept.stops, hasLength(2), reason: 'two colours stay');
  });

  testWidgets('Alt and a drag leaves a copy behind', (tester) async {
    final host = await _open(tester, _two.split(40));
    await tester.sendKeyDownEvent(LogicalKeyboardKey.altLeft);
    await _drag(tester, _at(tester, 40), _at(tester, 80));
    await tester.sendKeyUpEvent(LogicalKeyboardKey.altLeft);
    expect(host.kept.between, hasLength(2));
    expect(host.kept.between.first.position, 40);
    expect(host.kept.between.last.position, closeTo(80, 0.3));
    expect(host.kept.between.last.colour, host.kept.between.first.colour);
  });

  testWidgets('a midpoint drags, snaps to half way and makes way for a stop',
      (tester) async {
    final host = await _open(tester, _two);
    await _drag(tester, _at(tester, 50), _at(tester, 20));
    expect(host.kept.start.midpoint, closeTo(20, 0.3));
    await _drag(tester, _at(tester, 20), _at(tester, 100));
    expect(host.kept.start.midpoint, 100);
    final held = Offset(
        tester.getRect(find.byKey(_strip)).right - 26 - 13, _at(tester, 0).dy);
    await _drag(tester, held, _at(tester, 51));
    expect(host.kept.start.midpoint, 50);
    expect(host.kept.between, isEmpty);
    await tester.tapAt(_at(tester, 50));
    await tester.pumpAndSettle();
    expect(host.kept.between.single.position, closeTo(50, 0.5));
    expect(host.writes, 4);
  });

  testWidgets('Escape puts a drag back', (tester) async {
    final host = await _open(tester, _two.split(40));
    final hand = await tester.startGesture(_at(tester, 40));
    await hand.moveBy(const Offset(60, 0));
    await tester.pump();
    expect(host.shown.between.single.position, greaterThan(50));
    await tester.sendKeyEvent(LogicalKeyboardKey.escape);
    await hand.up();
    await tester.pumpAndSettle();
    expect(host.shown.between.single.position, 40);
    expect(host.writes, 0);
    expect(find.byKey(_strip), findsOneWidget);
  });

  testWidgets('a drag the system cancels, or a second finger, writes nothing',
      (tester) async {
    final host = await _open(tester, _two.split(40).split(70));
    final hand = await tester.startGesture(_at(tester, 40));
    await hand.moveBy(const Offset(40, 0));
    final other = await tester.startGesture(_at(tester, 70), pointer: 9);
    await other.moveBy(const Offset(40, 0));
    await other.up();
    await tester.pump();
    expect(host.shown.between.last.position, 70);
    await hand.cancel();
    await tester.pumpAndSettle();
    expect(host.shown.between.first.position, 40);
    expect(host.writes, 0);
  });

  testWidgets('a double click on a stop opens its colour, a drag does not',
      (tester) async {
    final host = await _open(tester, _two.split(60));
    final square = find.byKey(const Key('colour-picker-square'));
    await tester.tapAt(_at(tester, 60));
    await _drag(tester, _at(tester, 60), _at(tester, 40));
    expect(square, findsNothing);
    expect(host.kept.between.single.position, closeTo(40, 0.3));
    await tester.tapAt(_at(tester, 40));
    await tester.pump(const Duration(milliseconds: 60));
    expect(square, findsNothing);
    await tester.tapAt(_at(tester, 40));
    await tester.pumpAndSettle();
    await tester.tapAt(tester.getTopLeft(square) + const Offset(1, 1));
    await tester.pumpAndSettle();
    await tester.sendKeyEvent(LogicalKeyboardKey.enter);
    await tester.pumpAndSettle();
    final white = host.kept.between.single.colour;
    expect([white.r, white.g, white.b], everyElement(closeTo(1, 0.03)));
    expect(host.kept.start.colour, _rgb(1, 0, 0));
    expect(host.writes, 2);
  });

  for (final at in [Alignment.bottomLeft, Alignment.bottomRight]) {
    testWidgets('a colour opens beside the ramp, never over it ($at)',
        (tester) async {
      await _open(tester, _two, at: at);
      final editor =
          tester.getRect(find.byKey(const ValueKey('grad-editor')));
      await tester.tap(find.byKey(const ValueKey('grad-stop-colour')));
      await tester.pumpAndSettle();
      final picker = tester.getRect(find.byType(FloatSurface));
      expect((Offset.zero & const Size(800, 600)).expandToInclude(picker),
          Offset.zero & const Size(800, 600));
      expect(math.max(picker.left - editor.right, editor.left - picker.right),
          inInclusiveRange(1, 8));
    });
  }

  testWidgets('an open colour follows the ring that is clicked',
      (tester) async {
    final host = await _open(tester, _two.split(50));
    final swatch = find.byKey(const ValueKey('grad-stop-colour'));
    final square = find.byKey(const Key('colour-picker-square'));
    String hex() => tester
        .widget<EditableText>(find.descendant(
            of: find.byType(FloatSurface), matching: find.byType(EditableText))
          .last)
        .controller
        .text;
    await tester.tap(swatch);
    await tester.pumpAndSettle();
    expect(hex(), 'FF0000');
    await tester.tapAt(_at(tester, 100));
    await tester.pumpAndSettle();
    expect(square, findsOneWidget);
    expect(hex(), '0000FF');
    await tester.tapAt(tester.getTopLeft(square) + const Offset(1, 1));
    await tester.pumpAndSettle();
    expect(host.kept.end.colour.r, closeTo(1, 0.03));
    expect(host.kept.start.colour, _rgb(1, 0, 0));
    await tester.tapAt(_at(tester, 0));
    await tester.pumpAndSettle();
    expect(hex(), 'FF0000');
    await tester.tap(find.byKey(const Key('colour-picker-cancel')));
    await tester.pumpAndSettle();
    expect(host.kept.end.colour.r, closeTo(1, 0.03),
        reason: 'cancel is for the colour on show');
    await tester.tap(swatch);
    await tester.pumpAndSettle();
    expect(square, findsOneWidget);
    await tester.tap(swatch);
    await tester.pumpAndSettle();
    expect(square, findsNothing);
    expect(find.byKey(_strip), findsOneWidget);
    await tester.tapAt(const Offset(700, 500));
    await tester.pumpAndSettle();
    expect(find.byKey(_strip), findsNothing);
  });

  testWidgets('an open colour keeps a colour brighter than white it turns to',
      (tester) async {
    final host = await _open(tester,
        _two.copyWith(end: RampStop(position: 100, colour: _rgb(4, 2, 0.5))));
    await tester.tap(find.byKey(const ValueKey('grad-stop-colour')));
    await tester.pumpAndSettle();
    await tester.tapAt(_at(tester, 100));
    await tester.pumpAndSettle();
    final strip =
        tester.getRect(find.byKey(const Key('colour-picker-strip')));
    await tester.tapAt(strip.centerLeft + Offset(strip.width * 28 / 360, 0));
    await tester.pumpAndSettle();
    expect(host.kept.end.colour.r, closeTo(4, 0.05));
  });

  testWidgets('a midpoint goes half way or to a hard edge from its menu',
      (tester) async {
    tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
        SystemChannels.platform, (_) async => null);
    final host = await _open(tester, _two);
    await tester.tapAt(_at(tester, 50), buttons: kSecondaryButton);
    await tester.pumpAndSettle();
    await tester.tap(find.text('Hard edge'));
    await tester.pumpAndSettle();
    expect(host.kept.start.midpoint, 100);
    final dot = Offset(
        tester.getRect(find.byKey(_strip)).right - 26 - 13, _at(tester, 0).dy);
    final hand = await tester.startGesture(dot);
    await tester.pump(const Duration(seconds: 1));
    await hand.up();
    await tester.pumpAndSettle();
    await tester.tap(find.text('Halfway'));
    await tester.pumpAndSettle();
    expect(host.kept.start.midpoint, 50);
    expect(host.kept.between, isEmpty);
    expect(host.writes, 2);
  });

  testWidgets('a gradient is kept, used again and forgotten', (tester) async {
    final folder = Directory.systemTemp.createTempSync('lumit_gradients');
    Workspace.storeOverride = '${folder.path}/workspace.json';
    SavedGradients.reload();
    addTearDown(() {
      Workspace.storeOverride = null;
      SavedGradients.reload();
      folder.deleteSync(recursive: true);
    });
    final host = await _open(tester, _two.split(30));
    final add = find.byKey(const ValueKey('grad-saved-add'));
    final first = find.byKey(const ValueKey('grad-saved-0'));
    expect(first, findsNothing);
    await tester.tap(add);
    await tester.pumpAndSettle();
    await tester.tap(add);
    await tester.pumpAndSettle();
    expect(find.byKey(const ValueKey('grad-saved-1')), findsNothing,
        reason: 'the same gradient is kept once');
    await tester.tap(find.byKey(const ValueKey('grad-reverse')));
    await tester.pumpAndSettle();
    expect(host.kept.start.colour, _rgb(0, 0, 1));
    SavedGradients.reload();
    await tester.tap(first);
    await tester.pumpAndSettle();
    expect(host.kept.start.colour, _rgb(1, 0, 0));
    expect(host.kept.between.single.position, 30);
    await tester.tap(first, buttons: kSecondaryButton);
    await tester.pumpAndSettle();
    await tester.tap(find.text('Forget this gradient'));
    await tester.pumpAndSettle();
    expect(first, findsNothing);
    SavedGradients.reload();
    expect(SavedGradients.all, isEmpty);
  });

  testWidgets('a number typed is kept when another stop is chosen',
      (tester) async {
    final host = await _open(tester, _two.split(40));
    final field = find.byKey(const ValueKey('grad-stop-position'));
    await tester.tapAt(_at(tester, 40));
    await tester.pumpAndSettle();
    await tester.tap(field);
    await tester.pumpAndSettle();
    await tester.enterText(field, '66');
    await tester.tapAt(_at(tester, 0));
    await tester.pumpAndSettle();
    expect(host.kept.between.single.position, 66);
    expect(host.kept.start.position, 0);
    await tester.tap(find.byKey(const ValueKey('grad-remove')));
    await tester.pumpAndSettle();
    expect(host.kept.between, isEmpty);
    expect(host.kept.start.position, 66);
    expect(host.writes, 2);
  });

  testWidgets('the ends of a pair of colours stay opaque', (tester) async {
    final host = await _open(
        tester,
        _two.added(RampStop(
            position: 50, colour: _rgb(0, 1, 0), opacity: 30)),
        solidEnds: true);
    expect(find.byKey(const ValueKey('grad-stop-opacity')), findsNothing);
    await tester.tap(find.byKey(const ValueKey('grad-remove')));
    await tester.pumpAndSettle();
    expect(host.kept.start.colour, _rgb(0, 1, 0));
    expect(host.kept.start.opacity, 100);
  });

  testWidgets('reversed, spaced and pasted, one write each',
      (tester) async {
    final host =
        await _open(tester, _two.split(10).copyWith(choice: oklchMixing + 1));
    Future<void> press(String key) async {
      await tester.tap(find.byKey(ValueKey<String>(key)));
      await tester.pumpAndSettle();
    }

    String? clip = '#000 , #fff';
    tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
        SystemChannels.platform, (call) async {
      if (call.method == 'Clipboard.setData') {
        clip = (call.arguments as Map)['text'] as String;
      }
      return call.method == 'Clipboard.getData' ? {'text': clip} : null;
    });
    await press('grad-reverse');
    expect(host.kept.start.colour, _rgb(0, 0, 1));
    expect(host.kept.between.single.position, 90);
    Future<void> menu(String key) async {
      await tester.tapAt(_at(tester, 25), buttons: kSecondaryButton);
      await tester.pumpAndSettle();
      await press('grad-menu-$key');
    }

    await menu('even');
    expect(host.kept.between.single.position, 50);
    await menu('paste');
    expect(host.kept.between, isEmpty);
    expect(host.kept.end.colour, _rgb(1, 1, 1));
    expect(host.kept.mixing, oklchMixing);
    expect(host.writes, 3);
    await menu('copy');
    expect(clip,
        'linear-gradient(90deg in oklch, #000000 0%, #FFFFFF 100%)');
  });
}
