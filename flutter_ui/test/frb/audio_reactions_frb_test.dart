import 'dart:io';
import 'dart:math' as math;
import 'dart:typed_data';

import 'package:flutter/gestures.dart' show PointerDeviceKind, kSecondaryButton;
import 'package:flutter/rendering.dart' show RenderParagraph;
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/panels/drive_chain.dart' show likelySound;
import 'package:lumit_flutter/panels/effect_controls_panel_frb.dart';
import 'package:lumit_flutter/panels/effect_param_row_frb.dart';
import 'package:lumit_flutter/panels/graph_panel.dart';
import 'package:lumit_flutter/panels/layer_fold_frb.dart'
    show
        FoldGroupRow,
        ShapeValue,
        everyFoldPath,
        isGradientStopValue,
        layerFoldRows;
import 'package:lumit_flutter/panels/reaction_marks.dart';
import 'package:lumit_flutter/panels/reaction_window.dart';
import 'package:lumit_flutter/panels/retime_commands.dart';
import 'package:lumit_flutter/panels/shape_entries.dart';
import 'package:lumit_flutter/panels/timeline_shape_rows_frb.dart';
import 'package:lumit_flutter/src/rust/api/cut.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/graph.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/src/rust/api/layer/reactions.dart';
import 'package:lumit_flutter/src/rust/api/layer/reactions/retimed.dart';
import 'package:lumit_flutter/state/copies.dart';
import 'package:lumit_flutter/state/dock.dart';
import 'package:lumit_flutter/state/effect_target.dart';
import 'package:lumit_flutter/state/timeline_columns.dart' show ValueColumn;
import 'package:lumit_flutter/widgets/colour_picker.dart';
import 'package:lumit_flutter/widgets/controls.dart';
import 'package:uuid/uuid.dart';

import 'frb_test_support.dart';

String _tone() {
  const rate = 48000;
  final file = File(
      '${Directory.systemTemp.createTempSync('lumit-tone').path}/tone.wav');
  final data = ByteData(44 + rate * 4);
  for (final (at, word) in [
    (0, 'RIFF'),
    (8, 'WAVEfmt '),
    (36, 'data'),
  ]) {
    for (final (i, unit) in word.codeUnits.indexed) {
      data.setUint8(at + i, unit);
    }
  }
  void u32(int at, int v) => data.setUint32(at, v, Endian.little);
  void u16(int at, int v) => data.setUint16(at, v, Endian.little);
  u32(4, 36 + rate * 4);
  u32(16, 16);
  u16(20, 1);
  u16(22, 1);
  u32(24, rate);
  u32(28, rate * 2);
  u16(32, 2);
  u16(34, 16);
  u32(40, rate * 4);
  for (var i = 0; i < rate * 2; i++) {
    data.setInt16(44 + i * 2,
        (math.sin(2 * math.pi * 80 * i / rate) * 16000).round(), Endian.little);
  }
  file.writeAsBytesSync(data.buffer.asUint8List());
  return file.path;
}

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();
  setUpAll(initEngineForTests);
  setUpAll(() async {
    TestWidgetsFlutterBinding.ensureInitialized();
    for (final (family, file) in [
      ('Hanken Grotesk', 'HankenGrotesk-Medium'),
      ('Paper Mono', 'PaperMono-Regular'),
    ]) {
      final font = File('assets/fonts/$file.otf').readAsBytesSync();
      await (FontLoader(family)
            ..addFont(Future.value(ByteData.sublistView(font))))
          .load();
    }
  });

  ({LumitState state, LumitUiState uiState, LayerReference layer}) scene() {
    final p = freshProject();
    final comp = p.state.project!.newComposition(name: 'Scene');
    p.uiState.setSelectedComp(comp);
    comp.addSolidLayer();
    final layer = comp.getLayers().single;
    p.uiState.selectedLayer.value = layer;
    p.uiState.model.refresh();
    return (state: p.state, uiState: p.uiState, layer: layer);
  }

  Future<void> mount(WidgetTester tester, dynamic p, Widget child) async {
    const size = Size(1400, 900);
    tester.view.physicalSize = size;
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.reset);
    final messenger = tester.binding.defaultBinaryMessenger;
    messenger.setMockMethodCallHandler(
        SystemChannels.platform, (call) async => null);
    addTearDown(() =>
        messenger.setMockMethodCallHandler(SystemChannels.platform, null));
    await tester.pumpWidget(hostPanel(
        child: child, state: p.state, uiState: p.uiState, size: size));
    await tester.pump();
  }

  Future<void> choose(WidgetTester tester, List<String> keys) async {
    for (final key in keys) {
      await tester.tap(find.byKey(ValueKey<String>(key)));
      await tester.pumpAndSettle();
    }
  }

  Finder titled(String words) => find.byWidgetPredicate((w) =>
      w is Text && w.data?.toLowerCase() == words.toLowerCase());

  Future<void> unfold(WidgetTester tester, String reaction) =>
      choose(tester, ['fx-twirl-reaction-$reaction']);

  int bandsOn(LayerReference layer) => layer.frequencyBands(frame: 0).length;

  testWidgets('an effect row takes a reaction at once, and its menu opens it again',
      (tester) async {
    final p = scene();
    p.layer.addEffect(name: 'blur');
    p.uiState.model.refresh();
    await mount(tester, p, const EffectControlsPanelFrb());
    final row = find.byWidgetPredicate(
        (w) => w is EffectParamRowFrb && w.param.id == 'radius');
    Future<void> open() async {
      await tester.tapAt(tester.getTopLeft(row) + const Offset(60, 8),
          buttons: kSecondaryButton);
      await tester.pumpAndSettle();
    }

    await open();
    await choose(tester, [
      'param-menu-drive',
      'param-menu-react-radius',
    ]);
    expect(bandsOn(p.layer), 1);
    expect(find.byType(ReactionWindow), findsOneWidget);
    await choose(tester, ['reaction-close']);

    await open();
    await choose(tester, [
      'param-menu-drive',
      'param-menu-react-radius-edit',
    ]);
    expect(find.byType(ReactionWindow), findsOneWidget);
    expect(bandsOn(p.layer), 1);

    p.state.project!.undo();
    expect(bandsOn(p.layer), 0);
  });

  testWidgets('Scale reacts through a Transform effect, in one undo step',
      (tester) async {
    final p = scene();
    p.uiState.workspace.interface.transformInEffectControls = true;
    await mount(tester, p, const EffectControlsPanelFrb());
    await tester.tapAt(tester.getCenter(find.text('Scale').first),
        buttons: kSecondaryButton);
    await tester.pumpAndSettle();
    await choose(tester, [
      'param-menu-drive',
      'param-menu-react-scale_x-scale_y',
    ]);
    expect(p.layer.getEffects().single.name(), 'transform');
    expect(find.byType(ReactionWindow), findsOneWidget);
    expect(bandsOn(p.layer), 1);
    p.state.project!.undo();
    expect(p.layer.getEffects(), isEmpty);
    expect(bandsOn(p.layer), 0);
  });

  testWidgets('a copied range goes onto another band', (tester) async {
    final p = scene();
    p.layer.addEffect(name: 'blur');
    final blur = p.layer.getEffects().single.id();
    for (final param in ['radius', 'radius']) {
      p.layer.react(
          effect: blur,
          params: [param],
          reaction: 'pulse',
          hearing: const BridgeHearing.comp(),
          frame: 0);
    }
    final bands = p.layer.frequencyBands(frame: 0);
    final first = bands.first;
    p.layer.pasteBand(
      band: BridgeBand(
          id: first.id,
          from: 300,
          to: 3000,
          floor: -50,
          ceiling: -20,
          threshold: 40),
      onto: [first.id],
    );
    p.uiState.model.refresh();
    await mount(tester, p, const GraphPanelFrb());
    Future<void> open(BridgeBand band) async {
      final key = graphNodeKey(BridgeNodeRef.driver(band.id));
      await tester.tapAt(
          tester.getTopLeft(find.byKey(ValueKey<String>('graph-node-$key'))) +
              const Offset(20, 8),
          buttons: kSecondaryButton);
      await tester.pumpAndSettle();
    }

    await open(first);
    await choose(tester, ['graph-menu-copy-range']);
    p.layer.pasteBand(
      band: BridgeBand(
          id: first.id,
          from: 40,
          to: 120,
          floor: -40,
          ceiling: -10,
          threshold: 50),
      onto: [first.id],
    );
    await open(first);
    await choose(tester, ['graph-menu-paste-range']);
    final now = p.layer.frequencyBands(frame: 0).first;
    expect((now.from, now.to, now.floor, now.ceiling, now.threshold),
        (300, 3000, -50, -20, 40));
  });

  Future<({LumitState state, LumitUiState uiState, LayerReference layer})>
      reacting(WidgetTester tester, String reaction) async {
    final p = scene();
    p.layer.addEffect(name: 'blur');
    p.layer.react(
        effect: p.layer.getEffects().single.id(),
        params: ['radius'],
        reaction: reaction,
        hearing: const BridgeHearing.comp(),
        frame: 0);
    p.uiState.model.refresh();
    await mount(tester, p, const EffectControlsPanelFrb());
    expect(find.text('driven'), findsNothing);
    await tester.tap(find.byType(ReactionMark).first);
    await tester.pumpAndSettle();
    expect(find.byType(ReactionWindow), findsOneWidget);
    return p;
  }

  testWidgets('dragging the box writes one undo step', (tester) async {
    final p = await reacting(tester, 'pulse');
    BridgeBand band() => p.layer.frequencyBands(frame: 0).single;
    final was = band();
    final plot = find.byKey(const ValueKey('reaction-plot'));
    final area = tester.getRect(plot);
    double x(double hz) =>
        area.left + math.log(hz / 20) / math.log(1000) * area.width;
    double y(double db) => area.top + db / -72 * area.height;
    final hand = await tester.startGesture(Offset(x(70), y(-25)));
    for (var i = 1; i <= 5; i++) {
      await hand.moveTo(Offset(x(70 * (1 + i / 5)), y(-25)));
      await tester.pump();
    }
    expect(band(), was);
    await hand.up();
    await tester.pumpAndSettle();
    expect(band().from, greaterThan(60));
    expect(band().to / band().from, closeTo(3, 0.01));
    expect(band().floor, closeTo(-40, 0.01));
    p.state.project!.undo();
    expect(band(), was);
  });

  (Offset Function(double, double), Rect) plotOf(WidgetTester tester) {
    final area = tester.getRect(find.byKey(const ValueKey('reaction-plot')));
    return (
      (hz, db) => Offset(
          area.left + math.log(hz / 20) / math.log(1000) * area.width,
          area.top + db / -72 * area.height),
      area
    );
  }

  Future<void> pull(WidgetTester tester, Offset from, Offset by) async {
    final hand = await tester.startGesture(from, kind: PointerDeviceKind.mouse);
    for (var i = 1; i <= 4; i++) {
      await hand.moveTo(from + by * (i / 4));
      await tester.pump();
    }
    await hand.up();
    await hand.removePointer();
    await tester.pumpAndSettle();
  }

  testWidgets('a threshold at the top or the bottom comes back in the plot',
      (tester) async {
    final p = await reacting(tester, 'gate');
    BridgeBand band() => p.layer.frequencyBands(frame: 0).single;
    final first = band();
    for (final (put, inside, by) in [(100.0, 2.0, 40.0), (0.0, -2.0, -40.0)]) {
      p.layer.pasteBand(
          band: BridgeBand(
              id: first.id,
              from: first.from,
              to: first.to,
              floor: first.floor,
              ceiling: first.ceiling,
              threshold: put),
          onto: [first.id]);
      p.state.notifyDocumentChanged();
      p.uiState.model.refresh();
      await tester.pumpAndSettle();
      final (at, _) = plotOf(tester);
      final edge = put > 50 ? first.ceiling : first.floor;
      final from = at(math.sqrt(first.from * first.to), edge);
      await pull(tester, from + Offset(0, inside), Offset(0, by));
      await tester.pumpAndSettle();
      expect(band().threshold, isNot(put));
      expect((band().floor, band().ceiling), (first.floor, first.ceiling));
    }
  });

  testWidgets('a tiny box moves from its middle, and Shift moves it from afar',
      (tester) async {
    final p = await reacting(tester, 'pulse');
    BridgeBand band() => p.layer.frequencyBands(frame: 0).single;
    final first = band();
    p.layer.pasteBand(
        band: BridgeBand(
            id: first.id,
            from: 1000,
            to: 1060,
            floor: -31,
            ceiling: -29,
            threshold: 50),
        onto: [first.id]);
    p.state.notifyDocumentChanged();
    p.uiState.model.refresh();
    await tester.pumpAndSettle();
    final (at, _) = plotOf(tester);
    await pull(tester, at(1030, -30), const Offset(60, 0));
    await tester.pumpAndSettle();
    expect(band().to / band().from, closeTo(1.06, 0.001));
    expect(band().from, greaterThan(1200));
    final moved = band();
    await tester.sendKeyDownEvent(LogicalKeyboardKey.shiftLeft);
    await pull(tester, at(60, -60), const Offset(-60, 0));
    await tester.sendKeyUpEvent(LogicalKeyboardKey.shiftLeft);
    await tester.pumpAndSettle();
    expect(band().to / band().from, closeTo(1.06, 0.001));
    expect(band().from, lessThan(moved.from));
  });

  testWidgets('a side of the box is typed, in one undo step', (tester) async {
    final p = await reacting(tester, 'pulse');
    BridgeBand band() => p.layer.frequencyBands(frame: 0).single;
    final was = band();
    for (final (side, typed, reads) in [
      ('from', '60', () => band().from),
      ('ceiling', '-20', () => band().ceiling),
    ]) {
      final field = find.byKey(ValueKey<String>('reaction-$side'));
      await tester.tap(field);
      await tester.pumpAndSettle();
      await tester.enterText(
          find.descendant(of: field, matching: find.byType(EditableText)),
          typed);
      await tester.testTextInput.receiveAction(TextInputAction.done);
      await tester.pumpAndSettle();
      expect(reads(), double.parse(typed));
    }
    p.state.project!.undo();
    p.state.project!.undo();
    expect(band(), was);
  });

  testWidgets('a placed clip reacts from its own Scale row', (tester) async {
    final p = scene();
    final comp = p.uiState.selectedComp!;
    final shot = p.state.project!.newComposition(name: 'Shot')..addSolidLayer();
    comp.addSequenceLayer();
    expect(comp.cutPlaceComp(comp: shot, atFrame: 0), BridgeCutResult.done);
    p.uiState.model.refresh();
    final row = p.uiState.model.layers
        .firstWhere((e) => e.info.clips.isNotEmpty)
        .layer;
    p.uiState.selectTimelineClip(row, row.getClips().single.id);
    p.uiState.activePane.value = Panel.effectControls.pane();
    await mount(tester, p, const EffectControlsPanelFrb());
    await tester.tapAt(tester.getCenter(find.text('Scale').first),
        buttons: kSecondaryButton);
    await tester.pumpAndSettle();
    await choose(tester, [
      'param-menu-drive',
      'param-menu-react-scale_x-scale_y',
      'reaction-close',
    ]);
    expect(row.getEffects(), isEmpty);
    final made = row.getClips().single.reactions.single;
    expect((made.room, made.reaction), (true, 'pulse'));
    await tester.tap(find
        .descendant(
            of: find.byWidgetPredicate(
                (w) => w is ReactionMark && w.params.contains('scale_x')),
            matching: find.byType(HoverMark))
        .first);
    await tester.pumpAndSettle();
    expect(find.byType(ReactionWindow), findsOneWidget);
    expect(
        find.descendant(
            of: find.byType(ReactionWindow),
            matching: find.text(shownClipName(row.getClips().single))),
        findsOneWidget);
    await choose(tester, ['reaction-close']);
    p.state.project!.undo();
    expect(row.getClips().single.reactions, isEmpty);
  });

  test('the engine knows every shape value a saved reaction can name', () {
    final known =
        File('../crates/lumit-core/src/reactions/shapes.rs').readAsStringSync();
    final id = UuidValue.fromString(const Uuid().v4());
    for (final value in ShapeValue.values) {
      if (value == ShapeValue.path || isGradientStopValue(value)) continue;
      final name = shapePort(id, value).split('.').last;
      expect(known, contains('"$name"'), reason: value.name);
    }
  });

  testWidgets('the right button draws the box anew, in one undo step',
      (tester) async {
    final p = await reacting(tester, 'pulse');
    BridgeBand band() => p.layer.frequencyBands(frame: 0).single;
    final was = band();
    final (at, _) = plotOf(tester);
    final hand = await tester.startGesture(at(4000, -50),
        buttons: kSecondaryButton);
    await hand.moveTo(at(1000, -20));
    await tester.pump();
    await hand.moveTo(at(500, -10));
    await tester.pump();
    expect(band(), was);
    await hand.up();
    await tester.pumpAndSettle();
    expect(band().from, closeTo(500, 5));
    expect(band().to, closeTo(4000, 40));
    expect(band().floor, closeTo(-50, 0.5));
    expect(band().ceiling, closeTo(-10, 0.5));
    p.state.project!.undo();
    expect(band(), was);
  });

  testWidgets('the window grows, and holds every control at its smallest',
      (tester) async {
    for (final reaction in ['bounce', 'step', 'shape']) {
      await reacting(tester, reaction);
      final (_, before) = plotOf(tester);
      final grip = find.byKey(const ValueKey('window-resize-grip'));
      await tester.drag(grip, const Offset(200, 150));
      await tester.pumpAndSettle();
      final (_, after) = plotOf(tester);
      expect(after.width, closeTo(before.width + 200, 25));
      expect(after.height, closeTo(before.height + 150, 25));
      await tester.drag(grip, const Offset(-900, -700));
      await tester.pumpAndSettle();
      expect(tester.takeException(), isNull);
      expect(plotOf(tester).$2.height, greaterThan(70), reason: reaction);
    }
  });

  testWidgets('a curve picked for a custom shape is kept, in one undo step',
      (tester) async {
    final p = await reacting(tester, 'shape');
    BridgeHitShape shape() => p.layer
        .reactionOn(
            effect: p.layer.getEffects().single.id(), param: 'radius', frame: 0)!
        .shape!;
    final was = shape();
    await choose(tester, ['reaction-curve-release']);
    await choose(tester, ['easing-preset-snap', 'easing-apply']);
    expect(shape().releaseCurve, isNot(was.releaseCurve));
    expect(shape().attackCurve, was.attackCurve);
    p.state.project!.undo();
    expect(shape(), was);
  });

  testWidgets('a row that reacts keeps its own number, its keys and its mark',
      (tester) async {
    final p = await reacting(tester, 'pulse');
    await choose(tester, ['reaction-close']);
    final fx = p.layer.getEffects().single.id();
    expect(find.byKey(ValueKey<String>('fx-reacts-$fx-radius')), findsOneWidget);
    expect(find.byKey(ValueKey<String>('fx-driven-$fx-radius')), findsNothing);
    await choose(tester, ['fx-reaction-$fx-radius']);
    expect(find.byType(ReactionWindow), findsOneWidget);
  });

  testWidgets('a Transform row and the Reactions heading show the reaction',
      (tester) async {
    final p = scene();
    p.uiState.workspace.interface.transformInEffectControls = true;
    p.layer.react(
        params: ['scale_x', 'scale_y'],
        reaction: 'pulse',
        hearing: const BridgeHearing.comp(),
        frame: 0);
    p.uiState.model.refresh();
    await mount(tester, p, const EffectControlsPanelFrb());
    await tester.tap(find
        .descendant(
            of: find.byWidgetPredicate((w) =>
                w is ReactionMark && w.effect == null && w.params.contains('scale_x')),
            matching: find.byType(HoverMark))
        .first);
    await tester.pumpAndSettle();
    expect(find.byType(ReactionWindow), findsOneWidget);
    await choose(tester, ['reaction-close']);
    expect(find.byType(ReactionLine), findsOneWidget);
    expect(titled('Scale · Pulse'), findsOneWidget);
  });

  testWidgets('the window changes the reaction, its numbers, and removes it',
      (tester) async {
    final p = await reacting(tester, 'pulse');
    BridgeReaction? now() => p.layer.reactionOn(
        effect: p.layer.getEffects().single.id(), param: 'radius', frame: 0);
    final amount = now()!.amount;
    await tester.tap(find.byKey(const ValueKey('reaction-kind')));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Step').last);
    await tester.pumpAndSettle();
    expect((now()!.reaction, now()!.amount, now()!.steps), ('step', amount, 4));
    expect(find.byKey(const ValueKey('reaction-steps')), findsOneWidget);
    expect(find.byKey(const ValueKey('reaction-threshold')), findsOneWidget);
    await tester.tap(find.byKey(const ValueKey('reaction-range-treble')));
    await tester.pumpAndSettle();
    expect((now()!.band.from, now()!.band.to), (4000, 16000));
    await tester.tap(find.byKey(const ValueKey('reaction-remove')));
    await tester.pumpAndSettle();
    expect(now(), isNull);
    expect(p.layer.getGraph().nodes.where((n) => n.node is BridgeNodeRef_Driver),
        isEmpty);
    expect(find.byType(ReactionWindow), findsNothing);
  });

  testWidgets('Retime takes a reaction from its menu, tunes it and gives it up',
      (tester) async {
    final p = scene();
    final comp = p.uiState.selectedComp!;
    final clip = comp.precompose(
        layerIds: [p.layer.internallayerId],
        name: 'Clip',
        leaveAttributes: false,
        adjustDuration: false);
    final song = p.state.project!.importFootage(path: _tone());
    await tester.runAsync(() => comp.addAudioLayer(footage: song));
    final sound = comp
        .getLayers()
        .firstWhere((l) => l.internallayerId != clip.internallayerId);
    p.uiState.model.refresh();
    await mount(
        tester,
        p,
        Builder(
            builder: (context) => GestureDetector(
                behavior: HitTestBehavior.opaque,
                onTap: () =>
                    showRetimeMenuFor(context, clip, const Offset(40, 40)),
                child: const SizedBox.expand())));
    Future<void> settle(bool Function() done) async {
      for (var i = 0; i < 100 && !done(); i++) {
        await tester.runAsync(
            () => Future<void>.delayed(const Duration(milliseconds: 20)));
        await tester.pump();
      }
      await tester.pumpAndSettle();
    }

    BridgeReaction? now() => clip.reactionOn(
        effect: retimeSubject(), param: retimeSpeed, frame: 0);
    int keys() => switch (clip.getRetimeProperty()) {
          BridgeScalar_Keyframed(:final field0) => field0.length,
          _ => 0,
        };
    await tester.tapAt(const Offset(1200, 700));
    await tester.pumpAndSettle();
    const menu = 'param-menu-react-speed';
    await choose(tester, [menu]);
    await settle(() => find.byType(ReactionWindow).evaluate().isNotEmpty);
    expect(find.byType(ReactionWindow), findsOneWidget);
    expect((now()!.reaction, now()!.hears), ('pulse', sound.internallayerId));
    await choose(tester, ['reaction-kind']);
    await tester.tap(find.text('Gate').last);
    await settle(() => now()!.reaction == 'gate' && keys() > 2);
    expect((now()!.base, now()!.amount), (100, 100));
    expect(keys(), greaterThan(2));

    await tester.tap(find.byKey(const ValueKey('reaction-range-treble')));
    bool free() =>
        tester
            .widget<HouseButton>(find.byKey(const ValueKey('reaction-remove')))
            .onPressed !=
        null;
    await settle(() => now()!.band.from == 4000 && free());
    expect(now()!.band.to, 16000);
    expect(keys(), 2);
    p.state.project!.undo();
    expect(keys(), greaterThan(2));
    p.state.notifyDocumentChanged();
    p.uiState.model.refresh();
    await tester.pumpAndSettle();
    await choose(tester, ['reaction-remove']);
    expect(clip.getRetimeProperty(), isNull);
    expect(find.byType(ReactionWindow), findsNothing);
  });

  testWidgets('a colour steps through a list kept under Reactions',
      (tester) async {
    final p = scene();
    p.layer.addEffect(name: 'glow');
    p.uiState.model.refresh();
    await mount(tester, p, const EffectControlsPanelFrb());
    final glow = p.layer.getEffects().single.id();
    BridgeReaction? now() =>
        p.layer.reactionOn(effect: glow, param: 'tint', frame: 0);
    final row = find.byWidgetPredicate(
        (w) => w is EffectParamRowFrb && w.param.id == 'tint');
    await tester.ensureVisible(row);
    await tester.tapAt(tester.getTopLeft(row) + const Offset(60, 8),
        buttons: kSecondaryButton);
    await tester.pumpAndSettle();
    await choose(tester, ['param-menu-drive', 'param-menu-react-tint']);
    expect(find.byType(ReactionWindow), findsOneWidget);
    await choose(tester, ['reaction-kind']);
    expect(find.text('Bounce'), findsNothing);
    await tester.tap(find.text('Step').last);
    await tester.pumpAndSettle();
    expect(find.byKey(const ValueKey('reaction-switch')), findsNothing);
    await choose(tester, ['reaction-close']);
    await unfold(tester, '$glow-tint');
    final first = now()!.colours;
    expect(first, hasLength(3));

    final box = 'fx-reaction-$glow-tint';
    await choose(tester, ['$box-colour-add']);
    expect(now()!.colours, hasLength(4));
    final chip = find.byKey(ValueKey<String>('$box-colour-0'));
    final onto =
        tester.getCenter(find.byKey(ValueKey<String>('$box-colour-1')));
    final hand = await tester.startGesture(tester.getCenter(chip));
    await hand.moveBy(const Offset(20, 0));
    await tester.pump();
    await hand.moveTo(onto);
    await tester.pump();
    await hand.up();
    await tester.pumpAndSettle();
    expect(now()!.colours.take(2), [first[1], first[0]]);
    Focus.of(tester.element(chip)).requestFocus();
    await tester.pump();
    await tester.sendKeyDownEvent(LogicalKeyboardKey.shiftLeft);
    await tester.sendKeyEvent(LogicalKeyboardKey.f10);
    await tester.sendKeyUpEvent(LogicalKeyboardKey.shiftLeft);
    await tester.pumpAndSettle();
    await choose(tester, ['$box-colour-later']);
    expect(now()!.colours.take(2), [first[0], first[1]]);
    p.state.project!.undo();
    p.state.notifyDocumentChanged();
    p.uiState.model.refresh();
    await tester.pumpAndSettle();
    expect(now()!.colours.take(2), [first[1], first[0]]);
    await tester.tapAt(tester.getCenter(chip), buttons: kSecondaryButton);
    await tester.pumpAndSettle();
    await choose(tester, ['$box-colour-remove']);
    expect(now()!.colours, hasLength(3));
    expect(now()!.colours.first, first[0]);

    await choose(tester, ['fx-reaction-remove-$glow-tint']);
    expect(now(), isNull);
    expect(find.byType(ReactionLine), findsNothing);
  });

  testWidgets('a reaction opens to its numbers, and its name to the window',
      (tester) async {
    final p = scene();
    p.layer.addEffect(name: 'blur');
    final blur = p.layer.getEffects().single.id();
    p.layer.react(
        effect: blur,
        params: ['radius'],
        reaction: 'pulse',
        hearing: const BridgeHearing.comp(),
        frame: 0);
    p.uiState.model.refresh();
    await mount(tester, p, const EffectControlsPanelFrb());
    await unfold(tester, '$blur-radius');
    void type(String dial, double v) => tester
        .widget<DragValueField>(
            find.byKey(ValueKey<String>('fx-reaction-$blur-radius-$dial')))
        .onChanged(v);
    type('amount', 33);
    await tester.pumpAndSettle();
    type('decay', 0.5);
    await tester.pumpAndSettle();
    final now = p.layer.reactionOn(effect: blur, param: 'radius', frame: 0)!;
    expect((now.amount, now.decay), (33, 0.5));
    await tester.tap(titled('Gaussian blur · Radius · Pulse'));
    await tester.pumpAndSettle();
    expect(find.byType(ReactionWindow), findsOneWidget);
  });

  testWidgets('a closed reaction keeps its amount, or its first colour, at hand',
      (tester) async {
    final p = scene();
    for (final name in ['glow', 'glow']) {
      p.layer.addEffect(name: name);
    }
    final effects = p.layer.getEffects();
    effects.last.setCustomName(name: 'Soft light behind the title');
    p.layer.setEffects(effects: effects);
    final [glow, other] = p.layer.getEffects();
    for (final (fx, param) in [
      (glow, 'radius'),
      (glow, 'tint'),
      (other, 'radius'),
    ]) {
      p.layer.react(
          effect: fx.id(),
          params: [param],
          reaction: param == 'tint' ? 'step' : 'pulse',
          hearing: const BridgeHearing.comp(),
          frame: 0);
    }
    p.uiState.model.refresh();
    await mount(
        tester,
        p,
        const Align(
          alignment: Alignment.topLeft,
          child: SizedBox(width: 293, child: EffectControlsPanelFrb()),
        ));
    expect(tester.takeException(), isNull);
    Finder key(String id) => find.byKey(ValueKey<String>(id));
    final line = 'fx-reaction-line-${glow.id()}';

    final amount = key('$line-radius-amount');
    final name = tester.renderObject<RenderParagraph>(find.descendant(
        of: titled('Glow · Radius · Pulse'), matching: find.byType(RichText)));
    expect(name.didExceedMaxLines, isFalse);
    expect(tester.getTopLeft(amount).dx,
        closeTo(tester.getTopLeft(key('$line-tint-colour-0')).dx, 1));
    await tester.tap(amount);
    await tester.pumpAndSettle();
    await tester.enterText(
        find.descendant(of: amount, matching: find.byType(EditableText)), '35');
    await tester.testTextInput.receiveAction(TextInputAction.done);
    await tester.pumpAndSettle();
    expect(find.byType(ReactionWindow), findsNothing);
    expect(
        p.layer
            .reactionOn(effect: glow.id(), param: 'radius', frame: 0)!
            .amount,
        35);

    expect(key('fx-reaction-line-${other.id()}-radius-amount'), findsNothing);
    expect(key('$line-tint-colour-1'), findsNothing);
    final colours =
        p.layer.reactionOn(effect: glow.id(), param: 'tint', frame: 0)!.colours;
    tester
        .widget<ColourSwatchButton>(key('$line-tint-colour-0'))
        .onPicked(const PickedColour(0, 0, 1));
    await tester.pumpAndSettle();
    final now =
        p.layer.reactionOn(effect: glow.id(), param: 'tint', frame: 0)!.colours;
    expect((now.first.r, now.first.g, now.first.b), (0, 0, 1));
    expect(now.skip(1), colours.skip(1));

    await unfold(tester, '${glow.id()}-radius');
    expect(amount, findsNothing);
    expect(key('fx-reaction-${glow.id()}-radius-amount'), findsOneWidget);
  });

  testWidgets('a reaction opens and goes by keyboard', (tester) async {
    final p = scene();
    for (final param in ['rotation', 'opacity']) {
      p.layer.react(
          params: [param],
          reaction: 'pulse',
          hearing: const BridgeHearing.comp(),
          frame: 0);
    }
    p.uiState.model.refresh();
    await mount(
        tester,
        p,
        Shortcuts(
          shortcuts: WidgetsApp.defaultShortcuts,
          child: Actions(
            actions: WidgetsApp.defaultActions,
            child: const ValueTabScope(child: EffectControlsPanelFrb()),
          ),
        ));
    final effect = p.layer.getEffects().single.id();
    bool on(Key key) {
      final at = FocusManager.instance.primaryFocus?.context;
      var found = at?.widget.key == key;
      at?.visitAncestorElements((el) => !(found = found || el.widget.key == key));
      return found;
    }

    Future<void> enterOn(String id) async {
      final key = ValueKey<String>(id);
      for (var i = 0; i < 80 && !on(key); i++) {
        if (FocusManager.instance.primaryFocus is ValueEditorFocusNode) {
          await tester.sendKeyEvent(LogicalKeyboardKey.escape);
          await tester.pump();
        }
        await tester.sendKeyEvent(LogicalKeyboardKey.tab);
        await tester.pump();
      }
      expect(on(key), isTrue, reason: 'Tab reaches $id');
      await tester.sendKeyEvent(LogicalKeyboardKey.enter);
      await tester.pumpAndSettle();
    }

    final amount =
        find.byKey(ValueKey<String>('fx-reaction-$effect-rotation-amount'));
    FocusManager.instance.rootScope.traversalDescendants.first.requestFocus();
    await tester.pump();
    await enterOn('fx-twirl-reaction-$effect-rotation');
    expect(amount, findsOneWidget);
    await tester.sendKeyEvent(LogicalKeyboardKey.enter);
    await tester.pumpAndSettle();
    expect(amount, findsNothing);
    await enterOn('fx-reaction-remove-$effect-rotation');
    expect(find.byType(ReactionLine), findsOneWidget);
    final focus = FocusManager.instance.primaryFocus;
    expect(focus, isA<ControlFocusNode>());
    expect(focus!.context!.findAncestorWidgetOfExactType<ReactionLine>(),
        isNotNull);
  });

  testWidgets('a reaction shows once, and its boxes nowhere else',
      (tester) async {
    final p = scene();
    final layer = p.layer;
    layer.addEffect(name: 'blur');
    final blur = layer.getEffects().single.id();
    void react(UuidValue? effect, List<String> params) => layer.react(
        effect: effect,
        params: params,
        reaction: 'pulse',
        hearing: const BridgeHearing.comp(),
        frame: 0);
    react(blur, ['radius']);
    react(null, ['scale_x', 'scale_y']);
    p.uiState.model.refresh();
    await mount(tester, p, const EffectControlsPanelFrb());
    List<String> groups() => [
          for (final row in layerFoldRows(
              entry: p.uiState.model.byId(layer.internallayerId)!,
              open: everyFoldPath,
              hasAudio: false))
            if (row is FoldGroupRow) row.label,
        ];
    expect(layer.getEffects(), hasLength(2));
    expect(find.byType(ReactionLine), findsNWidgets(2));
    final card = find.byKey(ValueKey<String>('fx-card-$blur'));
    final effects = find.byKey(const ValueKey('fx-effects-group'));
    double top(Finder f) => tester.getTopLeft(f).dy;
    expect(top(find.byType(ReactionLine).last), lessThan(top(effects)));
    expect(top(effects), lessThan(top(card)));
    await tester.tap(effects);
    await tester.pumpAndSettle();
    expect(card, findsNothing);
    await choose(tester, ['fx-filter-mark']);
    await tester.enterText(
        find.descendant(
            of: find.byKey(const ValueKey('fx-filter')),
            matching: find.byType(EditableText)),
        'blur');
    await tester.pumpAndSettle();
    expect(card, findsOneWidget);
    expect(effects, findsNothing);
    await tester.sendKeyEvent(LogicalKeyboardKey.escape);
    await tester.pumpAndSettle();
    expect(card, findsNothing);
    p.uiState.revealEffect.value = blur;
    await tester.pumpAndSettle();
    expect(card, findsOneWidget);
    expect(find.byKey(const ValueKey('fx-drivers-group')), findsNothing);
    expect(titled('Transform'), findsNothing);
    expect(groups(), isNot(contains('Drivers')));
    expect(groups().where((g) => g == 'Transform'), hasLength(1));

    final graph = layer.getGraph();
    final last = graph.wiring.edges
        .firstWhere((e) => e.to ==
            BridgeInputRef.param(
                node: BridgeNodeRef.effect(blur), port: 'radius'));
    layer.setGraph(
        drivers: layer.getGraphDrivers(),
        wiring: BridgeGraphWiring(
            edges: [...graph.wiring.edges]..remove(last),
            layout: graph.wiring.layout,
            exposed: graph.wiring.exposed,
            groups: graph.wiring.groups,
            outUnwired: graph.wiring.outUnwired));
    p.state.notifyDocumentChanged();
    p.uiState.model.refresh();
    await tester.pumpAndSettle();
    expect(find.byType(ReactionLine), findsOneWidget);
    expect(find.byKey(const ValueKey('fx-drivers-group')), findsOneWidget);
    expect(groups(), contains('Drivers'));
  });

  testWidgets('a reaction switches off, and switches to adding up',
      (tester) async {
    final p = scene();
    p.layer.addEffect(name: 'blur');
    final blur = p.layer.getEffects().single.id();
    p.layer.react(
        effect: blur,
        params: ['radius'],
        reaction: 'pulse',
        hearing: const BridgeHearing.comp(),
        frame: 0);
    p.uiState.model.refresh();
    await mount(tester, p, const EffectControlsPanelFrb());
    BridgeReacting now() => p.uiState.model
        .byId(p.layer.internallayerId)!
        .info
        .reactions
        .single;
    await choose(tester, ['fx-enabled-hit-reaction-$blur-radius']);
    expect((now().on_, now().reaction), (false, 'pulse'));
    await choose(tester, ['fx-enabled-hit-reaction-$blur-radius']);
    expect(now().on_, isTrue);
    await unfold(tester, '$blur-radius');
    await choose(tester, ['fx-reaction-$blur-radius-switch']);
    expect(now().reaction, 'pulse_running');
    await tester.tap(titled('Gaussian blur · Radius · Pulse, adding up'));
    await tester.pumpAndSettle();
    await choose(tester, ['reaction-switch']);
    expect(now().reaction, 'pulse');
  });

  testWidgets('a new reaction hears what the last one hears', (tester) async {
    final p = scene();
    final comp = p.uiState.selectedComp!;
    final song = p.state.project!.importFootage(path: _tone());
    await tester.runAsync(() => comp.addAudioLayer(footage: song));
    final sound = comp
        .getLayers()
        .firstWhere((l) => l.internallayerId != p.layer.internallayerId);
    p.uiState.model.refresh();
    expect(likelySound(p.uiState, p.layer, 0),
        BridgeHearing.layer(sound.internallayerId));
    p.layer.react(
        params: ['rotation'],
        reaction: 'pulse',
        hearing: const BridgeHearing.comp(),
        frame: 0);
    p.uiState.model.refresh();
    expect(likelySound(p.uiState, p.layer, 0), const BridgeHearing.comp());
    await mount(tester, p, const SizedBox());
  });

  testWidgets('a clip in a Sequence layer takes a Retime reaction and gives it up',
      (tester) async {
    final p = scene();
    final comp = p.uiState.selectedComp!;
    final shot = p.state.project!.newComposition(name: 'Shot')..addSolidLayer();
    final song = p.state.project!.importFootage(path: _tone());
    await tester.runAsync(() => comp.addAudioLayer(footage: song));
    final sound = comp
        .getLayers()
        .firstWhere((l) => l.internallayerId != p.layer.internallayerId);
    comp.addSequenceLayer();
    expect(comp.cutPlaceComp(comp: shot, atFrame: 0), BridgeCutResult.done);
    p.uiState.model.refresh();
    final row = p.uiState.model.layers
        .firstWhere((e) => e.info.clips.isNotEmpty)
        .layer;
    BridgeClip clip() =>
        p.uiState.model.byId(row.internallayerId)!.info.clips.single;
    await mount(
        tester,
        p,
        Builder(
            builder: (context) => GestureDetector(
                behavior: HitTestBehavior.opaque,
                onTap: () => showClipRetimeMenu(context, p.uiState,
                    [(layer: row, clip: clip())], const Offset(40, 40)),
                child: const SizedBox.expand())));
    Future<void> settle(bool Function() done) async {
      for (var i = 0; i < 100 && !done(); i++) {
        await tester.runAsync(
            () => Future<void>.delayed(const Duration(milliseconds: 20)));
        await tester.pump();
      }
      await tester.pumpAndSettle();
    }

    await tester.tapAt(const Offset(1200, 700));
    await tester.pumpAndSettle();
    const menu = 'param-menu-react-speed';
    await choose(tester, [menu]);
    await settle(() => find.byType(ReactionWindow).evaluate().isNotEmpty);
    expect(clip().retimed, isTrue);
    expect(clip().reactions.single.reaction, 'pulse');
    expect(
        row
            .forGraph(clip().id)
            .reactionOn(effect: retimeSubject(), param: retimeSpeed, frame: 0)
            ?.hears,
        sound.internallayerId);
    await choose(tester, ['reaction-remove']);
    expect(clip().retimed, isFalse);
    expect(clip().reactions, isEmpty);
  });

  testWidgets('a reaction\'s boxes do not cover each other', (tester) async {
    final p = scene();
    p.layer.addEffect(name: 'blur');
    final blur = p.layer.getEffects().single.id();
    for (final (param, reaction) in [
      ('radius', 'oscillate_running'),
      ('mix', 'step')
    ]) {
      p.layer.react(
          effect: blur,
          params: [param],
          reaction: reaction,
          hearing: const BridgeHearing.comp(),
          frame: 0);
    }
    final boxes = presetGraphLayout(p.layer.getGraph()).boxes;
    expect(boxes.length, greaterThan(8));
    for (final (i, a) in boxes.indexed) {
      for (final b in boxes.skip(i + 1)) {
        expect(a.overlaps(b), isFalse, reason: '$a $b');
      }
    }
  });

  testWidgets('a shape reacts from its own row and keeps its value',
      (tester) async {
    final p = scene();
    const still = BridgeScalar.static_(0);
    const full = BridgeScalar.static_(100);
    const white = BridgeColour(
        r: BridgeScalar.static_(1),
        g: BridgeScalar.static_(1),
        b: BridgeScalar.static_(1),
        a: BridgeScalar.static_(1));
    BridgeVertex corner(double x, double y) => BridgeVertex(
        x: x, y: y, tanInX: 0, tanInY: 0, tanOutX: 0, tanOutY: 0);
    final id = UuidValue.fromString(const Uuid().v4());
    final comp = p.uiState.selectedComp!;
    final layer = comp.addShapeLayer(name: 'Art', contents: [
      BridgeShapeItem(
        id: id,
        name: 'Ring',
        vertices: [corner(0, 0), corner(60, 0), corner(60, 40)],
        closed: true,
        fill: null,
        stroke: white,
        strokeWidth: const BridgeScalar.static_(4),
        keepWidth: false,
        opacity: full,
        dashes: const [],
        dashOffset: still,
        gradient: 0,
        gradientColour: null,
        gradientStartX: still,
        gradientStartY: still,
        gradientEndX: still,
        gradientEndY: still,
        gradientStartOpacity: full,
        gradientEndOpacity: full,
        gradientHighlight: still,
        gradientHighlightAngle: still,
        gradientStartPosition: still,
        gradientEndPosition: full,
        gradientMidpoints: Float64List(0),
        gradientStops: const [],
        gradientMixing: 0,
        combine: 0,
        hidden: false,
        fillHidden: false,
        strokeHidden: false,
        pathKeys: const [],
      ),
    ]);
    p.uiState.selectedLayer.value = layer;
    p.uiState.model.refresh();
    await mount(
        tester,
        p,
        Column(children: [
          SizedBox(
            height: 30,
            child: ShapeValueRow(
              layer: layer,
              comp: comp,
              item: layer.getShapeContents().items.single,
              value: ShapeValue.strokeWidth,
              valueColumn: const ValueColumn(120, 0),
              playheadFrame: 0,
              onSeek: (_) {},
              onChanged: () {},
            ),
          ),
          const Expanded(child: EffectControlsPanelFrb()),
        ]));
    final port = shapePort(id, ShapeValue.strokeWidth);
    await tester.tapAt(
        tester.getTopLeft(find.byType(ShapeValueRow)) + const Offset(80, 15),
        buttons: kSecondaryButton);
    await tester.pumpAndSettle();
    await choose(tester, [
      'param-menu-drive',
      'param-menu-react-$port',
      'reaction-close',
    ]);
    final subject = shapesSubject();
    BridgeReaction? now() =>
        layer.reactionOn(effect: subject, param: port, frame: 0);
    expect(now()!.reaction, 'pulse');
    expect(titled('Ring · Stroke width · Pulse'), findsOneWidget);
    await unfold(tester, '$subject-$port');
    final amount =
        find.byKey(ValueKey<String>('fx-reaction-$subject-$port-amount'));
    await tester.tap(amount);
    await tester.pumpAndSettle();
    await tester.enterText(
        find.descendant(of: amount, matching: find.byType(EditableText)), '25');
    await tester.testTextInput.receiveAction(TextInputAction.done);
    await tester.pumpAndSettle();
    expect(now()!.amount, 25);
    expect(layer.getShapeContents().items.single.strokeWidth,
        const BridgeScalar.static_(4));
    await choose(tester, ['fx-reaction-remove-$subject-$port']);
    expect(now(), isNull);
  });
}
