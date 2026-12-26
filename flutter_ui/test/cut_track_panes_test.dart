import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/panels/cut_track_panes.dart';

void main() {
  const tops = [0.0, 40.0, 100.0, 180.0, 230.0];

  test('allocating room translates rows while keeping their heights', () {
    for (final fraction in [.25, .75]) {
      final panes = cutTrackPanes(tops, 2, 208, fraction);
      final picture = panes.first, sound = panes.last;
      expect(picture.viewport, 200 * fraction);
      expect(sound.top + sound.viewport, 208);
      expect(sound.top - picture.viewport, 8);
      expect(picture.contentTop(0) + picture.viewport, tops[2]);
      expect(sound.contentTop(0), tops[2]);
      expect(picture.extent, 100);
      expect(sound.extent, 130);
    }
  });

  test('each stack scrolls away from the separator independently', () {
    final panes = cutTrackPanes(tops, 2, 108, .5);
    expect(panes.first.contentTop(20), 30);
    expect(panes.last.contentTop(20), 120);
    for (final split in [0, tops.length - 1]) {
      final pane = cutTrackPanes(tops, split, 108, .5).single;
      expect(pane.viewport, 108);
      expect(pane.contentTop(20), split == 0 ? 20 : 102);
    }
  });
}
