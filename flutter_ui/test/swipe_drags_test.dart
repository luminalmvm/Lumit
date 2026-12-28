import 'dart:io';

import 'package:flutter_test/flutter_test.dart';

const _swiped = {
  'grade_nodes_frb.dart',
  'lfx_interface_panel.dart',
  'portfolio_dialogs.dart',
  'viewer_anchor.dart',
  'viewer_camera.dart',
  'viewer_crop.dart',
  'viewer_gizmo.dart',
  'viewer_paint.dart',
  'viewer_puppet.dart',
  'viewer_rotate.dart',
  'viewer_roto.dart',
  'viewer_shape_layer.dart',
  'viewer_type.dart',
  'viewer_view_cube.dart',
};

void main() {
  test('a drag handle leaves a two-finger swipe to what scrolls', () {
    final handle = RegExp(r'\bGestureDetector\(');
    final drags = RegExp(r'\bon(Pan|HorizontalDrag|VerticalDrag|Scale)\w*:');
    final found = <String>[];
    for (final file in Directory('lib').listSync(recursive: true)) {
      final name = file.uri.pathSegments.last;
      if (file is! File || !name.endsWith('.dart') || _swiped.contains(name)) {
        continue;
      }
      final source = file.readAsStringSync();
      for (final match in handle.allMatches(source)) {
        final own = StringBuffer();
        var depth = 0;
        for (var i = match.end; i < source.length && depth >= 0; i++) {
          final c = source[i];
          if ('([{'.contains(c)) depth++;
          if (depth == 0) own.write(c);
          if (')]}'.contains(c)) depth--;
        }
        if (drags.hasMatch(own.toString()) &&
            !own.toString().contains('supportedDevices')) {
          final line = '\n'.allMatches(source.substring(0, match.start)).length;
          found.add('${file.path}:${line + 1}');
        }
      }
    }
    expect(found, isEmpty);
  });
}
