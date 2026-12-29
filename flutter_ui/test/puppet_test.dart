
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/panels/viewer_puppet.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/state/tools.dart';

void main() {
  group('Which pin each tool places', () {
    test('one kind per tool', () {
      expect(puppetKindFor(ToolMode.puppetPosition),
          BridgePuppetPinKind.position);
      expect(puppetKindFor(ToolMode.puppetStarch), BridgePuppetPinKind.starch);
      expect(
          puppetKindFor(ToolMode.puppetOverlap), BridgePuppetPinKind.overlap);
      expect(puppetKindFor(ToolMode.puppetBend), BridgePuppetPinKind.bend);
    });
  });
}
