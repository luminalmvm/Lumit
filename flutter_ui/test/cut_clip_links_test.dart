import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/state/timeline_update.dart';

ClipLinks index(List<Set<String>> groups) {
  final index = ClipLinks();
  for (final (key, members) in groups.indexed) {
    for (final id in members) {
      index.add(id, key);
    }
  }
  return index;
}

void main() {
  test('a grouped picture brings linked sound through two memberships', () {
    final links = index([
      {'picture', 'sound'},
      {'picture', 'title'},
      {'title', 'linked title'},
      {'linked title', 'outside'},
    ]);
    expect(links.expand(['sound']).toList(), ['sound', 'picture', 'title']);
    expect(links.expand(['picture']).toList(),
        ['picture', 'sound', 'title', 'linked title']);
    expect(links.expand(['sound'], visible: (id) => id != 'picture'), {'sound'});
    expect(links.expand(['unlinked']), {'unlinked'});
    expect(links.expand(['sound', 'title']),
        {'sound', 'picture', 'title', 'linked title', 'outside'});
    links.remove('picture');
    expect(links.expand(['sound']), {'sound'});
  });

  test('a range across a large group includes each member once', () {
    final pictures = {for (var i = 0; i < 8192; i++) 'picture-$i'};
    final links = index([
      pictures,
      for (final picture in pictures) {picture, 'sound-$picture'},
    ]);
    final selected = links.expand(pictures);
    expect(selected.length, pictures.length * 2);
    expect(selected.containsAll(pictures), isTrue);
    expect(selected.containsAll(pictures.map((p) => 'sound-$p')), isTrue);
  });
}
