import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/panels/layer_source_menu.dart';
import 'package:lumit_flutter/shell/menu_bar_frb.dart' show MenuEntry;

void main() {
  test('Replace source reads its list once, however often the menu redraws',
      () {
    var reads = 0;
    final row = ReplaceSourceEntry(() {
      reads++;
      return [MenuEntry('Footage', () {}), MenuEntry('Solid', () {})];
    });

    expect(reads, 0, reason: 'nothing is read before the menu asks');
    // A redraw looks at the row's children and at whether it is enabled,
    // and an open menu redraws at every row the pointer crosses.
    for (var redraw = 0; redraw < 10; redraw++) {
      expect(row.children.length, 2);
      expect(row.enabled, isTrue);
    }
    expect(reads, 1);
    expect(identical(row.children, row.children), isTrue);
  });

  test('a menu opened again reads the list again', () {
    var reads = 0;
    List<MenuEntry> rows() {
      reads++;
      return const [];
    }

    ReplaceSourceEntry(rows).children;
    ReplaceSourceEntry(rows).children;
    expect(reads, 2);
  });
}
