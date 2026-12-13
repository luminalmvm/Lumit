
import 'package:flutter/foundation.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/panels/timeline_snap.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/src/rust/api/mixer.dart';
import 'package:lumit_flutter/src/rust/api/orient.dart';
import 'package:uuid/uuid.dart';

void main() {
  group("A Sequence layer's cuts", () {
    // A row whose start offset is not its in point: it starts half a second
    // before the frame it first shows, and its one clip sits a second into the
    // row. The clip's box is therefore drawn at frame 90, and the row's own in
    // point is frame 60.
    BridgeLayerEntry rowWithAClip() {
      final id = UuidValue.fromString(const Uuid().v4());
      return BridgeLayerEntry(
        layer: LayerReference(
          internalprojectId: id,
          internalcompId: id,
          internallayerId: id,
        ),
        info: BridgeLayerInfo(
          pitchFollowsSpeed: false,
          sends: const [],
          audioGainDb: 0,
          automationMode: BridgeAutomationMode.read,
          soloSafe: false,
          collapseForced: false,
          volumeDb: const BridgeScalar.static_(0),
          pan: const BridgeScalar.static_(0),
          wired: false,
          textAnimators: const [],
          name: 'Music',
          kind: BridgeLayerKind.sequence,
          switches: const BridgeLayerSwitches(
            visible: true,
            audible: true,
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
            inPoint: BridgeRational(num: 1, den: 1),
            outPoint: BridgeRational(num: 3, den: 1),
            startOffset: BridgeRational(num: 1, den: 2),
          ),
          inFrame: 60,
          outFrame: 180,
          clipFrames: [90],
          clips: [
            BridgeClip(
              id: id,
              audible: true,
              placeStart: const BridgeRational(num: 1, den: 1),
              placeDuration: const BridgeRational(num: 1, den: 1),
              gainDb: 0,
              startFrame: 90,
              endFrame: 150,
              startExact: 90,
              endExact: 150,
              retimed: false,
              retime: const BridgeScalar.static_(0),
              fadeIn: const BridgeClipFade(
                  seconds: 0, shape: BridgeClipFadeShape.linear()),
              fadeOut: const BridgeClipFade(
                  seconds: 0, shape: BridgeClipFadeShape.linear()),
              effects: const [],
              fx: true,
              sourceName: 'Take 3.wav',
              sourceIn: const BridgeRational(num: 0, den: 1),
              sourceOut: const BridgeRational(num: 1, den: 1),
              sourceIsComp: false,
              sourceIsSolid: false,
              source: id,
              opacity: 1,
              takes: const [],
            ),
          ],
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
          flow: false,
          flowInputRate: const BridgeScalar.static_(0),
          trackCorrected: false,
        ),
      );
    }

    test('the playhead target follows the playhead after the list is built',
        () {
      final playhead = ValueNotifier<int>(10);
      final targets = snapTargetsOf(
        layers: const [],
        compMarkers: const [],
        keyRows: const [],
        playheadFrame: playhead.value,
        playhead: playhead,
        work: (start: 0, end: 180, whole: true),
        fps: 60,
      );
      expect(targets.where((t) => t.kind == SnapKind.playhead).single.frame,
          10.0);

      // A scrub rebuilds no panel, so the list a drag holds is this same one.
      playhead.value = 75;
      expect(targets.where((t) => t.kind == SnapKind.playhead).single.frame,
          75.0,
          reason: 'a drag lands on where the playhead is, not where it was');
    });

    test('indexed Cut snapping preserves ties, exclusions and live scrubbing', () {
      final a = rowWithAClip(), b = rowWithAClip();
      final moving = a.info.clips.single.id.toString();
      final playhead = ValueNotifier<int>(90);
      addTearDown(playhead.dispose);
      final indexed = snapTargetsOf(
        layers: [a, b],
        compMarkers: const [],
        keyRows: const [(rowId: 'keys', frames: [89.6, 90.4, 149.5])],
        playheadFrame: 90,
        playhead: playhead,
        fps: 60,
        cutTargets: true,
      );
      for (final head in [90, 150, 500]) {
        playhead.value = head;
        final linear = indexed.toList();
        for (final scale in [0.05, 2.0, 40.0]) {
          final indexedLatch = PlayheadSnap()..begin(80);
          final linearLatch = PlayheadSnap()..begin(80);
          for (final at in [89.6, 90.0, 90.25, 91.0, 152.5, 150.0, 149.0]) {
            SnapResult snap(List<SnapTarget> targets) => snapFrame(
              frame: at, targets: targets, perFrame: scale, magnet: true,
              exclude: (t) => t.clipId == moving,
            );
            SnapTarget? scrub(PlayheadSnap latch, List<SnapTarget> targets) =>
                latch.update(frame: at, targets: targets, perFrame: scale,
                    enabled: true, lastFrame: 1000);
            expect(snap(indexed), snap(linear));
            expect(scrub(indexedLatch, indexed), scrub(linearLatch, linear));
          }
        }
      }
    });

    test('are the frames the clips are drawn at, offset and all', () {
      final row = rowWithAClip();
      final targets = snapTargetsOf(
        layers: [row],
        compMarkers: const [],
        keyRows: const [],
        playheadFrame: 0,
        work: (start: 0, end: 180, whole: true),
        fps: 60,
      );
      expect(
        targets
            .where((t) => t.kind == SnapKind.editPoint)
            .map((t) => t.frame)
            .toList(),
        [90.0, 150.0],
        reason: "a row's in point is not its start offset, and a clip's end "
            'is a place to land as much as its start',
      );
      expect(
        targets.where((t) => t.kind == SnapKind.editPoint).map((t) => t.clipId),
        everyElement(row.info.clips.single.id.toString()),
      );
    });
  });

  group('Cut playhead snapping', () {
    const edge = SnapTarget(10, SnapKind.editPoint, clipId: 'clip');
    const playhead = SnapTarget(8, SnapKind.playhead);
    final snap = PlayheadSnap();

    setUp(() => snap.begin(7));

    SnapTarget? seek(double frame, {bool enabled = true, double zoom = 10}) =>
        snap.update(
          frame: frame,
          perFrame: zoom,
          targets: const [edge, playhead],
          enabled: enabled,
          lastFrame: 50,
        );

    test('a nearby edge catches only when the pointer crosses it', () {
      expect(seek(9.8), isNull);
      expect(seek(10.2), edge);
      expect(seek(11), edge);
      expect(seek(11.3), isNull);
    });

    test('reversing releases immediately and can catch from the other side', () {
      expect(seek(10.6), edge);
      expect(seek(10.4), isNull);
      expect(seek(9.9), edge);
      expect(seek(8.7), isNull);
    });

    test('the latch uses screen pixels and ignores the playhead itself', () {
      expect(seek(8.1), isNull);
      expect(seek(10.5, zoom: 30), isNull);
    });

    test('bypassing the latch consumes the pointer movement', () {
      expect(seek(10.3, enabled: false), isNull);
      expect(seek(10.5), isNull);
    });
  });

  group('What a drag lands on', () {
    test('a moving clip can latch onto the stationary side of a cut', () {
      const previousEnd = SnapTarget(30, SnapKind.editPoint, clipId: 'previous');
      const movingStart = SnapTarget(30, SnapKind.editPoint, clipId: 'moving');
      const linkedStart = SnapTarget(30, SnapKind.editPoint, clipId: 'audio');
      final latch = TimelineDragSnap();
      ({int delta, SnapTarget? caught}) move(double frames) => snappedDelta(
        rawFrames: frames,
        perFrame: 10,
        sources: [30],
        targets: [movingStart, linkedStart, previousEnd],
        magnet: true,
        movingClipIds: {'moving', 'audio'},
        drag: latch,
      );
      expect(move(-0.8).caught, isNull);
      expect(move(0.8), (delta: 0, caught: previousEnd));
      expect(move(1.5).caught, isNull);
    });

    // Ten pixels per frame: the default twelve-pixel slop is therefore
    // 1.2 frames, which makes every case below easy to reason about.
    const perFrame = 10.0;

    test('a target within the slop takes the drag exactly', () {
      final r = snapFrame(
        frame: 12.37,
        targets: const [SnapTarget(12.5, SnapKind.marker)],
        perFrame: perFrame,
        magnet: true,
      );
      expect(r.frame, 12.5, reason: 'it lands ON the marker, not near it');
      expect(r.caught, const SnapTarget(12.5, SnapKind.marker));
    });

    test('the nearest target wins when several are in reach', () {
      final r = snapFrame(
        frame: 12.4,
        targets: const [
          SnapTarget(12.0, SnapKind.layerIn),
          SnapTarget(12.5, SnapKind.marker),
          SnapTarget(12.7, SnapKind.playhead),
        ],
        perFrame: perFrame,
        magnet: true,
      );
      expect(r.caught?.kind, SnapKind.marker);
      expect(r.frame, 12.5);
    });

    /// **The spec's rule that makes snapping feel right at every zoom**:
    /// distance is measured in screen pixels, never in time. The same target,
    /// the same distance in frames, is caught when zoomed out and missed when
    /// zoomed in.
    test('the reach is in pixels, so the magnification is the precision', () {
      const target = [SnapTarget(14, SnapKind.marker)];
      expect(
        snapFrame(
                frame: 12, targets: target, perFrame: 6.0, magnet: true)
            .caught,
        isNull,
      );
      expect(
        snapFrame(frame: 12, targets: target, perFrame: 5.0, magnet: true)
            .caught,
        const SnapTarget(14, SnapKind.marker),
      );
      expect(
        snapFrame(frame: 12, targets: target, perFrame: 50.0, magnet: true)
            .caught,
        isNull,
      );
    });
  });

  /// **A place is offered once.** A baked After Effects camera keys all seven
  /// of its curves on every frame, so the panel gathered seventeen thousand
  /// keyframe targets for the two thousand frames they sit on — a list rebuilt
  /// with the panel and walked again on every pointer move of a drag.
  group('The keyframe places the gatherer offers', () {
    List<double> keyFrames(List<SnapKeyRow> rows, {String? exceptRow}) =>
        snapTargetsOf(
          layers: const [],
          compMarkers: const [],
          keyRows: rows,
          playheadFrame: 0,
          work: (start: 0, end: 100, whole: true),
          fps: 25,
          exceptRow: exceptRow,
        )
            .where((t) => t.kind == SnapKind.keyframe)
            .map((t) => t.frame)
            .toList();

    test('a frame the dragged lane shares with another is still offered', () {
      // Leaving the dragged row out may not take away a place another lane
      // also has: frame four stands because `b` is keyed there too.
      expect(
        keyFrames(const [
          (rowId: 'a', frames: [4.0, 9.0]),
          (rowId: 'b', frames: [4.0]),
        ], exceptRow: 'a'),
        [4.0],
      );
    });
  });
}
