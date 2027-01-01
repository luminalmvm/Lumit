import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/state/effect_target.dart';
import 'package:uuid/uuid.dart';

void main() {
  test('a clip whose id is a layer\'s with its version turned over has a crop row', () {
    final v4 = UuidValue.fromString(const Uuid().v4());
    final layer = LayerReference(
      internalprojectId: v4,
      internalcompId: v4,
      internallayerId: v4,
      edit: null,
      graphClip: null,
    );
    final clips = [
      for (final id in [
        '616cbf7e-f84e-4efe-8b30-51e9974817c5',
        '616cbf7e-f84e-befe-8b30-51e9974817c5',
        '616cbf7e-f84e-befe-0b30-51e9974817c5',
      ])
        UuidValue.fromString(id),
    ];
    final EffectTarget none = (layer: layer, clip: null);
    final crops = {
      none.emptyCrop.id,
      for (final clip in clips) (layer: layer, clip: clip).emptyCrop.id,
    };
    expect(crops, hasLength(4));
    expect(crops, {
      none.emptyCrop.id,
      for (final clip in clips) (layer: layer, clip: clip).emptyCrop.id,
    });
  });
}
