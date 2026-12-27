import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/panels/audio_timeline_clips_frb.dart';
import 'package:lumit_flutter/panels/cut_timeline_tracks.dart';
import 'package:lumit_flutter/panels/layer_fold_frb.dart';
import 'package:lumit_flutter/panels/timeline_bar_frb.dart';
import 'package:lumit_flutter/panels/timeline_extras_frb.dart';
import 'package:lumit_flutter/panels/volume_band_frb.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/src/rust/api/mixer.dart';
import 'package:lumit_flutter/src/rust/api/orient.dart';
import 'package:uuid/uuid.dart';

void main() {
  group('the gain line maps dB down the box', () {
    const strip = 60.0;
    const box = strip - 4;

    test('a y read back is the dB it was drawn from', () {
      for (final db in [0.0, -6.0, -24.0, volumeBandFloorDb]) {
        expect(volumeBandDbOfY(audioClipGainY(db, strip) - 2, box, topDb: clipGainTopDb),
            closeTo(db, 0.001));
      }
    });

    test('each dB sits its share of the way down', () {
      for (final (db, y) in const [
        (0.0, 1.0),
        (-6.0, 6.4),
        (-24.0, 22.6),
        (volumeBandFloorDb, box - 1),
      ]) {
        expect(volumeBandY(db, box, topDb: 0), closeTo(y, 1e-9));
      }
    });
  });

  BridgeLayerEntry entry(String name,
      {BridgeLayerKind kind = BridgeLayerKind.footage, bool audible = true, List<BridgeClip> clips = const []}) {
    final id = UuidValue.fromString(const Uuid().v4());
    return BridgeLayerEntry(
      layer: LayerReference(
        internalprojectId: id,
        internalcompId: id,
        internallayerId: id,
      ),
      info: BridgeLayerInfo(
        hasTimelineSpan: true,
        pitchFollowsSpeed: false,
        sends: const [],
        audioGainDb: 0,
        automationMode: BridgeAutomationMode.read,
        soloSafe: false,
        collapseForced: false,
        volumeDb: const BridgeScalar.static_(0),
        pan: const BridgeScalar.static_(0),
        wired: false,
        name: name,
        kind: kind,
        switches: BridgeLayerSwitches(
          visible: true,
          audible: audible,
          locked: false,
          solo: false,
          threeD: false,
          fx: true,
          motionBlur: false,
          collapse: false,
          shy: false,
          acceptsLights: true,
        ),
        blend: 0,
        span: const BridgeSpan(
          inPoint: BridgeRational(num: 0, den: 1),
          outPoint: BridgeRational(num: 1, den: 1),
          startOffset: BridgeRational(num: 0, den: 1),
        ),
        inFrame: 0,
        outFrame: 10,
        clips: clips,
        transform: BridgeTransform(
          orient: BridgeOrient.off,
          anchorX: const BridgeScalar.static_(0),
          anchorY: const BridgeScalar.static_(0),
          positionX: const BridgeScalar.static_(0),
          positionY: const BridgeScalar.static_(0),
          positionZ: const BridgeScalar.static_(0),
          scaleX: const BridgeScalar.static_(100),
          scaleY: const BridgeScalar.static_(100),
          rotation: const BridgeScalar.static_(0),
          rotationX: const BridgeScalar.static_(0),
          rotationY: const BridgeScalar.static_(0),
          opacity: const BridgeScalar.static_(100),
        ),
        axisModes: const BridgeAxisModes(
          anchor: BridgeAxisMode.combined,
          position: BridgeAxisMode.combined,
          scale: BridgeAxisMode.linked,
        ),
        effects: const [],
        styles: const [],
        drivers: const [],
        label: 0,
        masks: const [],
        paint: const [],
        shapeContents: const [],
        markers: const [],
        flowInputRate: const BridgeScalar.static_(0),
        trackCorrected: false,
      ),
    );
  }

  BridgeClip clipAt(String id, int start, int end) => BridgeClip(
        id: UuidValue.fromString(id),
        audible: true,
        placeStart: const BridgeRational(num: 0, den: 1),
        placeDuration: const BridgeRational(num: 1, den: 1),
        startFrame: start,
        endFrame: end,
        startExact: start.toDouble(),
        endExact: end.toDouble(),
        retimed: false,
        fadeIn: const BridgeClipFade(
            seconds: 0, shape: BridgeClipFadeShape.linear()),
        fadeOut: const BridgeClipFade(
            seconds: 0, shape: BridgeClipFadeShape.linear()),
        effects: const [],
        fx: true,
        gainDb: 0,
        gain: const BridgeScalar.static_(0),
        sourceName: 'Take.wav',
        sourceIn: const BridgeRational(num: 0, den: 1),
        sourceOut: const BridgeRational(num: 1, den: 1),
        sourceIsComp: false,
        source: UuidValue.fromString(id),
        opacity: 1,
        takes: const [],
      );

  group('Which clip a press takes hold of', () {
    const axis = TimelineAxis(frames: 100, width: 1012);
    final early = clipAt('11111111-1111-1111-1111-111111111111', 0, 40);
    final later = clipAt('22222222-2222-2222-2222-222222222222', 30, 70);
    final track = cutTimelineTracks([
      entry('Sound', kind: BridgeLayerKind.audio, clips: [early, later]),
    ], hasAudio: const {}).single;

    test('an edge before a body, so a crossfade keeps its earlier tail', () {
      final hit = cutClipGrabAt(track, axis, axis.xOf(40) - 3);
      expect(hit?.clip.id, early.id,
          reason: "the later clip's box covers the join, and took the press");
      expect(hit?.grab, BarGrab.trimOut);
    });
  });

  group("A clip's drop-down", () {
    final fxId = UuidValue.fromString(const Uuid().v4());
    final clipId = UuidValue.fromString(const Uuid().v4());
    final reverb = BridgeEffectInstanceInfo(
      transformCrop: false,
      id: fxId,
      name: 'clap:com.example.reverb',
      // Named, so the heading needs no trip to the catalogue for its label -
      // this test holds no engine.
      customName: 'Reverb',
      enabled: false,
      audio: true,
      values: const [],
      linkedPairs: const [],
      derivedParams: const [],
      hiddenRows: const [],
      disabledRows: const [],
      hideDisabledRows: false,
      rowOptions: const [],
      rowLabels: const [],
    );
    final sound = BridgeClip(
      id: clipId,
      audible: true,
      placeStart: const BridgeRational(num: 0, den: 1),
      placeDuration: const BridgeRational(num: 1, den: 1),
      startFrame: 0,
      endFrame: 24,
      startExact: 0,
      endExact: 24,
      retimed: false,
      fadeIn:
          const BridgeClipFade(seconds: 0, shape: BridgeClipFadeShape.linear()),
      fadeOut:
          const BridgeClipFade(seconds: 0, shape: BridgeClipFadeShape.linear()),
      effects: [reverb],
      fx: true,
      gainDb: 0,
      gain: const BridgeScalar.static_(0),
      sourceName: 'Take 3.wav',
      sourceIn: const BridgeRational(num: 0, den: 1),
      sourceOut: const BridgeRational(num: 1, den: 1),
      sourceIsComp: false,
      source: clipId,
      opacity: 1,
      takes: const [],
    );

    test('opens on to the clip name, then a heading per effect', () {
      final owner = clipFoldPrefix(clipId);
      final rows = clipFoldRows(clip: sound, open: {owner});
      expect(rows.length, 2);
      expect((rows.first as FoldGroupRow).label, 'Take 3.wav');
      expect(rows.first.depth, 1);
      final fx = rows.last as FoldGroupRow;
      expect(fx.depth, 2);
      expect(fx.open, isFalse, reason: 'each effect twirls for itself');
      expect(fx.enabled, isFalse,
          reason: 'the heading wears the effect\'s own bypass tick');
    });

    test('a path roots under the clip, which is no layer id', () {
      final path = foldRowPath(
        'some-layer',
        FoldEffectParamRow(
          reverb,
          const BridgeParamInfo(
            id: 'mix',
            label: 'Mix',
            kind: BridgeParamKind.action(),
            unit: BridgeUnit.raw,
            derived: false,
          ),
          null,
          depth: 3,
          clip: clipId,
        ),
      );
      expect(path, '${clipFoldPrefix(clipId)}/effects/$fxId/mix');
      expect(layerIdOfPath(path), clipFoldPrefix(clipId),
          reason: 'a clip prefix cannot be mistaken for a layer');
      expect(effectIdOfPath('${clipFoldPrefix(clipId)}/effects/$fxId'),
          fxId.toString());
      expect(
          isUnderPath('${clipFoldPrefix(clipId)}/effects/$fxId', path), isTrue);
    });
  });
}
