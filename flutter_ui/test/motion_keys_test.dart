import 'dart:typed_data';

import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/panels/graph_maths.dart';
import 'package:lumit_flutter/panels/motion_keys.dart';
import 'package:lumit_flutter/panels/viewer_gizmo.dart';
import 'package:lumit_flutter/panels/viewer_layer_map.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/src/rust/api/orient.dart';
import 'package:uuid/uuid.dart';

const _fps = 25;

BridgeRational _at(int frame) => BridgeRational(num: frame, den: _fps);

BridgeScalar _keyed(List<(int, double)> keys) => BridgeScalar.keyframed([
      for (final (frame, value) in keys)
        BridgeKeyframe(
          time: _at(frame),
          value: value,
          interpIn: const BridgeSideInterp.linear(),
          interpOut: const BridgeSideInterp.linear(),
        ),
    ]);

const _still = BridgeScalar.static_(0);

BridgeTransform _transform(
        {BridgeScalar x = _still,
        BridgeScalar y = _still,
        BridgeScalar z = _still,
        BridgeScalar roll = _still}) =>
    BridgeTransform(
      anchorX: _still,
      anchorY: _still,
      positionX: x,
      positionY: y,
      positionZ: z,
      scaleX: const BridgeScalar.static_(100),
      scaleY: const BridgeScalar.static_(100),
      orient: BridgeOrient.off,
      rotation: _still,
      rotationX: roll,
      rotationY: _still,
      opacity: const BridgeScalar.static_(100),
    );

List<BridgeMotionKey> _path(List<(int, double, double, double)> keys) => [
      for (final (frame, x, y, z) in keys)
        BridgeMotionKey(time: _at(frame), frame: frame, x: x, y: y, z: z),
    ];

List<(double, double)> _values(BridgeScalar scalar) => [
      for (final key in keysOf(scalar))
        ((rationalSeconds(key.time) * _fps).roundToDouble(), key.value),
    ];

void main() {
  final corners = [(0, 0.0, 0.0, 0.0), (20, 300.0, 0.0, 0.0), (50, 300.0, 400.0, 0.0)];
  final path = _path(corners);
  final along = _transform(
    x: _keyed([for (final (f, x, _, _) in corners) (f, x)]),
    y: _keyed([for (final (f, _, y, _) in corners) (f, y)]),
  );

  test('joining the ends makes room for the way back in the same time', () {
    final joined = transformWithEndsJoined(along, path, _at)!;
    expect(_values(joined.positionX), [(0, 0), (12, 300), (29, 300), (50, 0)]);
    expect(_values(joined.positionY), [(0, 0), (12, 0), (29, 400), (50, 0)]);
    expect(joined.positionZ, _still);
    expect(joined.rotationX, _still);
  });

  test('ends that are joined come apart by losing the last key', () {
    final ring = _path([...corners, (60, 0.0, 0.0, 0.0)]);
    expect(endsJoined(ring), isTrue);
    expect(endsJoined(path), isFalse);
    expect(otherEnd(ring, 0)!.frame, 60);
    expect(otherEnd(ring, 3)!.frame, 0);
    expect(otherEnd(ring, 1), isNull);
    final open = transformWithoutKey(
        _transform(x: _keyed([(0, 0), (20, 300), (50, 300), (60, 0)])),
        ring,
        ring.last);
    expect(_values(open.positionX), [(0, 0), (20, 300), (50, 300)]);
  });

  test('rotation keyed apart from the path is left alone', () {
    for (final roll in [
      _keyed([(0, 0), (100, 360)]),
      _keyed([(0, 0), (10, 90), (50, 360)]),
    ]) {
      final tf = withPath(along, roll: roll, z: _keyed([(0, 0), (30, 900)]));
      final joined = transformWithEndsJoined(tf, path, _at)!;
      expect(joined.rotationX, roll);
      expect(joined.positionZ, tf.positionZ);
      final cut = transformWithoutKey(tf, path, path.last);
      expect(cut.rotationX, roll);
      expect(_values(cut.positionX), [(0, 0), (20, 300)]);
    }
    final rolled = withPath(along, roll: _keyed([(0, 5), (50, 90)]));
    expect(_values(transformWithEndsJoined(rolled, path, _at)!.rotationX),
        [(0, 5), (29, 90), (50, 5)]);
    expect(_values(transformWithoutKey(rolled, path, path.last).rotationX),
        [(0, 5)]);
  });

  test('keys that share a place or a frame', () {
    final still = _path([(0, 5.0, 5.0, 0.0), (20, 5.0, 5.0, 0.0), (50, 5.0, 5.0, 0.0)]);
    expect(transformWithEndsJoined(along, still, _at), isNull);

    BridgeRational t(int num) => BridgeRational(num: num, den: 100);
    final close = [
      for (final (time, x) in [(0, 0.0), (41, 100.0), (43, 200.0), (200, 300.0)])
        BridgeMotionKey(
            time: t(time), frame: time * _fps ~/ 100, x: x, y: 0, z: 0),
    ];
    final joined = transformWithEndsJoined(
        _transform(
            x: BridgeScalar.keyframed([
          for (final key in close)
            BridgeKeyframe(
                time: key.time,
                value: key.x,
                interpIn: const BridgeSideInterp.linear(),
                interpOut: const BridgeSideInterp.linear()),
        ])),
        close,
        _at)!;
    expect(_values(joined.positionX),
        [(0, 0), (5, 100), (6, 200), (25, 300), (50, 0)]);
  });

  test('joined ends roll together and keep their whole turns', () {
    final ring = _path([...corners, (60, 0.0, 0.0, 0.0)]);
    final tf = _transform(
        roll: _keyed([(0, 10), (20, 0), (50, 0), (60, 370)]));
    expect(_values(transformWithRoll(tf, ring, ring.first, 0).rotationX),
        [(0, 0), (20, 0), (50, 0), (60, 360)]);
    expect(_values(transformWithRoll(tf, ring, ring.last, 400).rotationX),
        [(0, 40), (20, 0), (50, 0), (60, 400)]);
  });

  test('a path with no frame to spare cannot be joined', () {
    final tight = _path([(0, 0.0, 0.0, 0.0), (1, 9.0, 0.0, 0.0), (2, 9.0, 9.0, 0.0)]);
    expect(transformWithEndsJoined(along, tight, _at), isNull);
  });

  test('rolling one key leaves the others as they were', () {
    final rolled = transformWithRoll(
        _transform(roll: const BridgeScalar.static_(10)), path, path[1], 55);
    expect(_values(rolled.rotationX), [(0, 10), (20, 55), (50, 10)]);
    final again = transformWithRoll(rolled, path, path[2], -5);
    expect(_values(again.rotationX), [(0, 10), (20, 55), (50, -5)]);
  });

  test('an axis that was still is keyed only once a key leaves it', () {
    expect(keyedAt(_still, path, path[1], 0), _still);
    expect(_values(keyedAt(_still, path, path[1], 70)),
        [(0, 0), (20, 70), (50, 0)]);
  });

  test('a press on the line finds the nearest frame without a key', () {
    UuidValue id() => UuidValue.fromString(const Uuid().v4());
    final layer = id();
    final box = LayerBox(
      layer: LayerReference(
          internalprojectId: id(), internalcompId: id(), internallayerId: layer),
      id: layer,
      map: ViewerLayerMap.of(
        positionX: 0,
        positionY: 0,
        anchorX: 0,
        anchorY: 0,
        scaleXPercent: 100,
        scaleYPercent: 100,
        rotationDegrees: 0,
        origin: const Offset(10, 20),
        viewScale: 0.5,
      ),
      bounds: const Size(8, 8),
      draggable: true,
      scalable: true,
      rotationDegrees: 0,
      motionPath: BridgeMotionPath(
        firstFrame: 5,
        samples: Float64List.fromList(
            [for (var i = 0; i <= 4; i++) ...[i * 40.0, 100.0]]),
        depths: Float64List(0),
        keys: _path([(5, 0.0, 100.0, 0.0), (9, 160.0, 100.0, 0.0)]),
      ),
    );
    expect(headingAt(box.motionPath!, 5), (40.0, 0.0, 0.0));
    expect(headingAt(box.motionPath!, 7), (80.0, 0.0, 0.0));
    expect(headingAt(box.motionPath!, 9), (40.0, 0.0, 0.0));
    int? at(double x, double y) => motionLineAt([box], Offset(x, y), 6)?.frame;
    expect(at(10 + 42, 70 + 4), 7);
    expect(at(10 + 22, 70), 6);
    expect(at(10 + 3, 70), 6, reason: 'the key itself keeps its frame');
    expect(at(10 + 42, 70 + 9), isNull);
    final grown = pathWithKey(box.motionPath!, keyOnPath(box.motionPath!, 7, _at(7)));
    expect([for (final key in grown.keys) (key.frame, key.x)],
        [(5, 0), (7, 80), (9, 160)]);
  });
}
