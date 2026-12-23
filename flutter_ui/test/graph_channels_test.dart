
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/panels/graph_channels.dart';
import 'package:lumit_flutter/panels/layer_fold_frb.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/src/rust/api/mixer.dart';
import 'package:lumit_flutter/src/rust/api/orient.dart';
import 'package:uuid/uuid.dart';

BridgeKeyframe key(int seconds, double value) => BridgeKeyframe(
      time: BridgeRational(num: seconds, den: 1),
      value: value,
      interpIn: const BridgeSideInterp.linear(),
      interpOut: const BridgeSideInterp.linear(),
    );

BridgeLayerEntry entry({required BridgeScalar volumeDb}) {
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
      volumeDb: volumeDb,
      pan: const BridgeScalar.static_(0),
      wired: false,
      textAnimators: const [],
      name: 'Music',
      kind: BridgeLayerKind.audio,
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
        inPoint: BridgeRational(num: 0, den: 1),
        outPoint: BridgeRational(num: 1, den: 1),
        startOffset: BridgeRational(num: 0, den: 1),
      ),
      inFrame: 0,
      outFrame: 10,
      clipFrames: const [],
      clips: const [],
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

void main() {
  test('a value set on a frame that has a key replaces the key', () {
    for (final (num, den) in [(60, 1), (25, 1), (24000, 1001)]) {
      for (var frame = 0; frame < 200; frame++) {
        List<BridgeKeyframe> put(List<BridgeKeyframe> keys, double value) =>
            withKeyAt(keys, frame.toDouble(), value, num / den, num, den);
        final keys = put(put(const [], 1), 2);
        expect([for (final k in keys) k.value], [2.0],
            reason: 'frame $frame at $num/$den');
      }
    }
  });

  group('the Volume row resolves to a graph channel', () {
    final keyed = BridgeScalar.keyframed([key(0, 0), key(2, -12)]);
    final music = entry(volumeDb: keyed);
    final id = music.layer.internallayerId.toString();
    final path = '${audioPath(id)}/volume';

    test('carrying the same keys the lane diamonds draw', () {
      final channels = graphChannels(layers: [music], selected: [path]);
      expect(channels, hasLength(1));
      final channel = channels.single;
      expect(channel.volume, isTrue);
      expect(channel.path, path);
      expect(channel.scalar, keyed);
      expect([for (final k in channel.keys) k.value], [0.0, -12.0]);
    });
  });
}
