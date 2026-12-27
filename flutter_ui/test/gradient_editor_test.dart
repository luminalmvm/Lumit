import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/panels/gradient_ramp.dart';
import 'package:lumit_flutter/panels/gradient_stops_popover.dart';
import 'package:lumit_flutter/src/rust/api/assets.dart';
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
  const _Host(this.first, {super.key, this.solidEnds = false});

  @override
  State<_Host> createState() => _HostState();
}

class _HostState extends State<_Host> {
  late GradientRamp kept = widget.first;
  late GradientRamp shown = widget.first;
  int writes = 0;

  @override
  Widget build(BuildContext context) => Align(
        alignment: Alignment.topLeft,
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
    {bool solidEnds = false}) async {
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
                  builder: (_) => _Host(ramp, key: key, solidEnds: solidEnds)),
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

Offset _at(WidgetTester tester, double percent, {double dy = 52}) {
  final box = tester.getRect(find.byKey(_strip));
  return Offset(
      box.left + 14 + (box.width - 28) * percent / 100, box.top + dy);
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
    await tester.tapAt(_at(tester, 25, dy: 28));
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

  testWidgets('a midpoint drags, and a double click puts it back',
      (tester) async {
    final host = await _open(tester, _two);
    await _drag(tester, _at(tester, 50), _at(tester, 20));
    expect(host.kept.start.midpoint, closeTo(20, 0.3));
    await _drag(tester, _at(tester, 20), _at(tester, 100));
    expect(host.kept.start.midpoint, 100);
    final held = Offset(
        tester.getRect(find.byKey(_strip)).right - 14 - 12, _at(tester, 0).dy);
    await tester.tapAt(held);
    await tester.pump(const Duration(milliseconds: 60));
    await tester.tapAt(held);
    await tester.pumpAndSettle();
    expect(host.kept.start.midpoint, 50);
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

  testWidgets('Escape in the picker puts its drag back', (tester) async {
    final host = await _open(tester, _two);
    final square = find.byKey(const Key('colour-picker-square'));
    final hand = await tester.startGesture(tester.getCenter(square));
    await hand.moveBy(const Offset(30, 10));
    await hand.moveBy(const Offset(30, 10));
    await tester.pump();
    expect(host.shown.start.colour, isNot(_rgb(1, 0, 0)));
    await tester.sendKeyEvent(LogicalKeyboardKey.escape);
    await hand.moveBy(const Offset(5, 5));
    await hand.up();
    await tester.pumpAndSettle();
    expect(host.shown.start.colour, _rgb(1, 0, 0));
    expect(host.writes, 0);
    expect(square, findsOneWidget);
    await tester.tapAt(tester.getTopLeft(square) + const Offset(1, 1));
    await tester.pumpAndSettle();
    expect(host.kept.start.colour.g, closeTo(1, 0.03));
    expect(host.writes, 1);
  });

  testWidgets('a colour over one keeps its room', (tester) async {
    final host = await _open(
        tester, _two.withStop(0, RampStop(position: 0, colour: _rgb(3, 1, 1))));
    final red = find.byKey(const Key('colour-picker-R'));
    for (final typed in ['1.1', '2.5']) {
      await tester.tap(red);
      await tester.pumpAndSettle();
      await tester.enterText(red, typed);
      await tester.testTextInput.receiveAction(TextInputAction.done);
      await tester.pumpAndSettle();
    }
    expect(host.kept.start.colour.r, closeTo(2.5, 0.01));
  });

  testWidgets('the picker and the list work on the chosen stop',
      (tester) async {
    final host = await _open(tester, _two.split(40));
    await tester.tap(find.byKey(const ValueKey('grad-stop-2')));
    await tester.pumpAndSettle();
    await tester
        .tapAt(tester.getTopLeft(find.byKey(const Key('colour-picker-square'))) +
            const Offset(1, 1));
    await tester.pumpAndSettle();
    final white = host.kept.between.single.colour;
    expect([white.r, white.g, white.b], everyElement(closeTo(1, 0.03)));
    expect(host.kept.start.colour, _rgb(1, 0, 0));
    final field = find.byKey(const ValueKey('grad-stop-position-2'));
    await tester.tap(field);
    await tester.pumpAndSettle();
    await tester.enterText(field, '66');
    await tester.testTextInput.receiveAction(TextInputAction.done);
    await tester.pumpAndSettle();
    expect(host.kept.between.single.position, 66);
    await tester.tap(find.byKey(const ValueKey('grad-stop-remove-0')));
    await tester.pumpAndSettle();
    expect(host.kept.between, isEmpty);
    expect(host.kept.start.position, 66);
  });

  testWidgets('a hex typed is kept when another stop is chosen',
      (tester) async {
    final host = await _open(tester, _two);
    final hex = find.descendant(
        of: find.byKey(const ValueKey('grad-editor')),
        matching: find.byWidgetPredicate((w) =>
            w is EditableText && w.controller.text.length == 6));
    await tester.tap(hex);
    await tester.enterText(hex, '00ff00');
    await tester.pump();
    await tester.tapAt(_at(tester, 100));
    await tester.pumpAndSettle();
    expect(host.kept.start.colour.g, closeTo(1, 1e-3));
    expect(host.kept.end.colour, _rgb(0, 0, 1));
    await tester.tap(hex);
    await tester.enterText(hex, 'ffffff');
    await tester.pump();
    final hand = await tester.startGesture(_at(tester, 30, dy: 28));
    await tester.pump();
    expect(host.kept.end.colour, _rgb(1, 1, 1));
    await tester.sendKeyEvent(LogicalKeyboardKey.escape);
    await hand.up();
    await tester.pumpAndSettle();
    expect(host.shown.between, isEmpty);
    expect(host.writes, 2);
  });

  testWidgets('the ends of a pair of colours stay opaque', (tester) async {
    final host = await _open(
        tester,
        _two.added(RampStop(
            position: 50, colour: _rgb(0, 1, 0), opacity: 30)),
        solidEnds: true);
    expect(find.byKey(const ValueKey('grad-stop-opacity-0')), findsNothing);
    await tester.tap(find.byKey(const ValueKey('grad-stop-remove-0')));
    await tester.pumpAndSettle();
    expect(host.kept.start.colour, _rgb(0, 1, 0));
    expect(host.kept.start.opacity, 100);
  });

  testWidgets('reversed, spaced, mixed and pasted, one write each',
      (tester) async {
    final host = await _open(tester, _two.split(10));
    Future<void> press(String key) async {
      await tester.tap(find.byKey(ValueKey<String>(key)));
      await tester.pumpAndSettle();
    }

    await press('grad-reverse');
    expect(host.kept.start.colour, _rgb(0, 0, 1));
    expect(host.kept.between.single.position, 90);
    await press('grad-even');
    expect(host.kept.between.single.position, 50);
    await press('grad-mixing');
    await tester.tap(find.text('OKLCh'));
    await tester.pumpAndSettle();
    expect(host.kept.mixing, oklchMixing);
    String? clip = '#000 , #fff';
    tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
        SystemChannels.platform, (call) async {
      if (call.method == 'Clipboard.setData') {
        clip = (call.arguments as Map)['text'] as String;
      }
      return call.method == 'Clipboard.getData' ? {'text': clip} : null;
    });
    await press('grad-more');
    await press('grad-menu-paste');
    expect(host.kept.between, isEmpty);
    expect(host.kept.end.colour, _rgb(1, 1, 1));
    expect(host.kept.mixing, oklchMixing);
    expect(host.writes, 4);
    await press('grad-more');
    await press('grad-menu-copy');
    expect(clip,
        'linear-gradient(90deg in oklch, #000000 0%, #FFFFFF 100%)');
  });
}
