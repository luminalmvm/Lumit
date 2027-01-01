// The drag settings After Effects CS6's Fast Previews gave: the adaptive
// resolution limit, wireframe drags and Caps Lock suspending the Viewer.
// Off and Auto when absent, so an older settings file behaves as it did.

import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/src/rust/api/shell.dart' show BridgeVideoDecoder;
import 'package:lumit_flutter/state/settings.dart';

void main() {
  test('an older file reads as Auto, no wireframe, Caps Lock on, shown size on',
      () {
    final p = PerformanceSettings.fromJson(const {});
    expect(p.dragResolutionLimit, 0);
    expect(p.wireframeDrags, isFalse);
    expect(p.capsLockSuspends, isTrue);
    expect(p.decodeAtShownSize, isTrue);
    expect(p.fullWhenPaused, isFalse);
    expect(p.videoDecoder, BridgeVideoDecoder.automatic);
    expect(
        PerformanceSettings.fromJson(const {'hardware_decode': false})
            .videoDecoder,
        BridgeVideoDecoder.software);
  });

  test('preview caching defaults to on and keeps an explicit off setting', () {
    final settings = PerformanceSettings.fromJson(const {});
    expect(settings.previewCacheEnabled, isTrue);
    settings.previewCacheEnabled = false;
    expect(PerformanceSettings.fromJson(settings.toJson()).previewCacheEnabled,
        isFalse);
  });

  test('the drag settings round-trip, and an odd limit is Auto', () {
    final p = PerformanceSettings(
        dragResolutionLimit: 8,
        wireframeDrags: true,
        capsLockSuspends: false,
        videoDecoder: BridgeVideoDecoder.vulkan,
        decodeAtShownSize: false,
        fullWhenPaused: true);
    final back = PerformanceSettings.fromJson(p.toJson());
    expect(back.dragResolutionLimit, 8);
    final fixed = PerformanceSettings(dragResolutionLimit: 1);
    expect(PerformanceSettings.fromJson(fixed.toJson()).dragResolutionLimit, 1);
    expect(back.wireframeDrags, isTrue);
    expect(back.capsLockSuspends, isFalse);
    expect(back.decodeAtShownSize, isFalse);
    expect(back.fullWhenPaused, isTrue);
    expect(back.videoDecoder, BridgeVideoDecoder.vulkan);
    expect(
        PerformanceSettings.fromJson(const {'drag_resolution_limit': 3})
            .dragResolutionLimit,
        0);
  });
}
