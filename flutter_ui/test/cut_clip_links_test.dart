import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/panels/cut_timeline_tracks.dart';

void main() {
  test('a grouped picture brings linked sound through two memberships', () {
    final links = CutClipLinks([
      {'picture', 'sound'},
      {'picture', 'title'},
      {'title', 'linked title'},
      {'linked title', 'outside'},
    ]);
    expect(links.expand(['sound']).toList(), ['sound', 'picture', 'title']);
    expect(links.expand(['picture']).toList(),
        ['picture', 'sound', 'title', 'linked title']);
    expect(links.expand(['unlinked']), {'unlinked'});
    expect(links.expand(['sound', 'title']),
        {'sound', 'picture', 'title', 'linked title', 'outside'});
  });

  test('a range across a large group includes each member once', () {
    final pictures = {for (var i = 0; i < 8192; i++) 'picture-$i'};
    final links = CutClipLinks([
      pictures,
      for (final picture in pictures) {picture, 'sound-$picture'},
    ]);
    final selected = links.expand(pictures);
    expect(selected.length, pictures.length * 2);
    expect(selected.containsAll(pictures), isTrue);
    expect(selected.containsAll(pictures.map((p) => 'sound-$p')), isTrue);
  });
}
