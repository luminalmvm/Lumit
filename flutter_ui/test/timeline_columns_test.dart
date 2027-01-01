import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/state/timeline_columns.dart';

void main() {
  double modes(Map<String, dynamic>? kept) =>
      columnsFromJson(kept).widths[TimelineGroup.render]!;
  Map<String, dynamic> kept(int version, int cells) => {
        'version': version,
        'widths': {'render': cells * switchCellWidth, 'parent': 64.0},
      };

  test('Modes opens on every cell, and a width dragged to is kept', () {
    expect(modeCellsFor(modes(null)), ModeCell.values.toSet());
    expect(modes(kept(2, 3)), renderGroupWidth);
    expect(modes(kept(2, 4)), 4 * switchCellWidth);
    expect(modes(kept(columnsVersion, 3)), 3 * switchCellWidth);
  });

  test('a Parent width kept since version 2 is the one dragged to', () {
    double parent(int version) =>
        columnsFromJson(kept(version, 6)).widths[TimelineGroup.parent]!;
    expect(parent(1), parentGroupWidth);
    expect(parent(2), 64);
  });
}
