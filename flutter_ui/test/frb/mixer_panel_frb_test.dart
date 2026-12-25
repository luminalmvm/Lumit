
import 'package:flutter/gestures.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/panels/audio_meters_feed.dart';
import 'package:lumit_flutter/panels/graph_maths.dart' show keysOf, rationalSeconds;
import 'package:lumit_flutter/panels/mixer_live.dart';
import 'package:lumit_flutter/panels/mixer_meter.dart' show MixFader;
import 'package:lumit_flutter/panels/mixer_panel_frb.dart';
import 'package:lumit_flutter/src/rust/api/audio.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/project_item.dart';
import 'package:lumit_flutter/state/comp_time.dart' show sampledColour;
import 'package:lumit_flutter/state/group_clock.dart';

import 'frb_test_support.dart';

void main() {
  setUpAll(initEngineForTests);

  /// A feed the test pulses by hand: never started, so no timer runs, and
  /// `read` answers whatever the test sets.
  AudioMeterFeed handFeed() {
    final feed = AudioMeterFeed();
    feed.read = () => const [];
    addTearDown(feed.dispose);
    return feed;
  }

  Future<({dynamic state, dynamic ui, dynamic comp, AudioMeterFeed feed})>
      mount(WidgetTester tester) async {
    final p = freshProject();
    final comp = p.state.project!.newComposition(name: 'Mix');
    comp.addSolidLayer();
    p.uiState.setSelectedComp(comp);
    p.uiState.model.refresh();
    final feed = handFeed();
    await tester.pumpWidget(hostPanel(
      state: p.state,
      uiState: p.uiState,
      child: RepaintBoundary(
        key: const ValueKey('mixer-shell'),
        child: MixerPanelFrb(feed: feed),
      ),
    ));
    await settleFrb(tester, minRounds: 4);
    return (state: p.state, ui: p.uiState, comp: comp, feed: feed);
  }

  group('Mixer (frb)', () {
    /// Dragging the master fader writes `Composition.master_volume_db` — one
    /// commit on release, so one undo step.
    testWidgets('the master fader writes the master gain', (tester) async {
      final p = await mount(tester);
      expect(p.comp.masterVolumeDb(), 0.0);

      final fader = find.byKey(const ValueKey('fader-master'));
      final centre = tester.getCenter(fader);
      // A mouse, as on the desk this app ships for: touch slop swallows a
      // short test drag. Several moves, because the first only wins the
      // recogniser the arena and a real drag is a stream of them anyway.
      final gesture =
          await tester.startGesture(centre, kind: PointerDeviceKind.mouse);
      for (var i = 0; i < 4; i++) {
        await gesture.moveBy(const Offset(0, 10));
        await tester.pump();
      }
      await gesture.up();
      await tester.pump();

      final db = p.comp.masterVolumeDb();
      expect(db, lessThan(0.0),
          reason: 'pulling the fader down turns the sum down');
      expect(db, greaterThanOrEqualTo(-60.0));
      // The fader also answers a double-click (reset to unity), so its
      // recogniser holds the double-tap window open after the release; let it
      // lapse rather than ending the test with its timer pending.
      await tester.pump(kDoubleTapTimeout);
    });

    testWidgets('Escape before the first move leaves the level alone',
        (tester) async {
      final p = await mount(tester);
      p.comp.setMasterVolumeDb(db: -7.0);
      p.ui.model.refresh();
      await tester.pump();
      final gesture = await tester.startGesture(
          tester.getCenter(find.byKey(const ValueKey('fader-master'))),
          kind: PointerDeviceKind.mouse);
      await gesture.moveBy(const Offset(0, 2));
      await tester.pump();
      await tester.sendKeyEvent(LogicalKeyboardKey.escape);
      await gesture.up();
      await tester.pump(kDoubleTapTimeout);
      expect(p.comp.masterVolumeDb(), -7.0);
    });

    testWidgets('a fader let go in a slowed group keys the playhead',
        (tester) async {
      final p = freshProject();
      final comp = p.state.project!.newComposition(name: 'Mix');
      comp.addSolidLayer();
      final layer = comp.getLayers().single;
      final fps = comp.fps();
      BridgeScalar keyed(List<(int, double)> keys) => BridgeScalar.keyframed([
            for (final (frame, value) in keys)
              BridgeKeyframe(
                  time: comp.timeOfFrame(frame: frame),
                  value: value,
                  interpIn: const BridgeSideInterp.linear(),
                  interpOut: const BridgeSideInterp.linear()),
          ]);
      layer.setVolumeDb(value: keyed([(0, 0), (100, 0)]));
      final group = comp.createLayerGroup(name: 'Slow');
      comp.moveGroupEntries(
          entries: [layer.internallayerId],
          target: group,
          drop: BridgeGroupDrop.inside);
      comp.setGroupRetime(
          group: group, enabled: true, value: keyed([(0, 0), (240, 120 / fps)]));
      clearGroupClocks();
      p.uiState.setSelectedComp(comp);
      p.uiState.model.refresh();
      p.uiState.playheadFrame.value = 80;
      final entry = p.uiState.model.layers.single;
      final on = onClock(comp, layer);
      mixerTouch(on, volumeOf(entry), -6);
      mixerRelease(on, volumeOf(entry), p.uiState);
      p.uiState.model.refresh();
      final keys = keysOf(p.uiState.model.layers.single.info.volumeDb);
      expect(keys, hasLength(3));
      expect(rationalSeconds(keys[1].time) * fps, closeTo(40, 1e-3));
      clearGroupClocks();
    });

    testWidgets('sound a layer is given later gets its strip', (tester) async {
      final p = await mount(tester);
      final item = p.state.project!.importFootage(path: 'C:/nowhere/a.mp4');
      p.comp.addFootageLayer(footage: item, asSequence: false);
      final layer = p.comp.getLayers().firstWhere(
          (l) => l.getInfo().source == ItemReference.footage(item));
      p.ui.model.refresh();
      final strip = find.byKey(ValueKey('fader-${layer.internallayerId}'));
      await settleFrb(tester, minRounds: 8);
      expect(strip, findsNothing);

      await tester.runAsync(() => item.relink(path: silentWavFile()));
      p.ui.model.refresh();
      await settleFrb(tester, until: () => strip.evaluate().isNotEmpty);
      expect(strip, findsOneWidget);
    });

    testWidgets('a level with an expression reads what it comes to',
        (tester) async {
      final p = await mount(tester);
      final item = p.state.project!.importFootage(path: silentWavFile());
      p.comp.addFootageLayer(footage: item, asSequence: false);
      final layer = p.comp.getLayers().firstWhere(
          (l) => l.getInfo().source == ItemReference.footage(item));
      const minus = BridgeScalar.expression(
          'time * -10', BridgeExpressionLanguage.javaScript);
      layer.setVolumeDb(value: minus);
      p.ui.model.refresh();
      p.ui.playheadFrame.value = p.comp.fps().round();
      final fader = find.byKey(ValueKey('fader-${layer.internallayerId}'));
      await settleFrb(tester, until: () => fader.evaluate().isNotEmpty);
      expect(tester.widget<MixFader>(fader).db, closeTo(-10, 0.2));
      const second =
          BridgeScalar.expression('time', BridgeExpressionLanguage.javaScript);
      expect(
          sampledColour(
              const BridgeColour(r: second, g: second, b: second, a: second),
              const BridgeRational(num: 1, den: 2),
              layer),
          everyElement(closeTo(0.5, 1e-6)));
    });

    /// The repaint gate this panel ships with: a meter tick repaints the meter
    /// band inside its own boundary and repaints **nothing else** — the strips,
    /// wells and faders never hear the timer.
    testWidgets('a meter tick repaints only the meter band', (tester) async {
      final p = await mount(tester);

      int paints(String key) {
        final boundary = tester.renderObject<RenderRepaintBoundary>(
            find.byKey(ValueKey<String>(key)).first);
        return boundary.debugSymmetricPaintCount +
            boundary.debugAsymmetricPaintCount;
      }

      final bandBefore = paints('meter-band-');
      final shellBefore = paints('mixer-shell');

      for (var i = 1; i <= 10; i++) {
        p.feed.read = () => [
              BridgeAudioMeter(
                layer: '',
                kind: BridgeMeterKind.master,
                peakLeft: i / 10,
                peakRight: i / 10,
                rmsLeft: i / 20,
                rmsRight: i / 20,
                clipped: false,
                gainReductionDb: 0,
              ),
            ];
        p.feed.tick();
        await tester.pump(const Duration(milliseconds: 16));
      }

      expect(paints('meter-band-'), greaterThan(bandBefore),
          reason: 'the bars did not redraw, so nothing was measured');
      expect(paints('mixer-shell'), shellBefore,
          reason: 'a meter tick redrew the panel around the bars');
    });
  });
}

