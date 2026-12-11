import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/panels/timeline_metrics_frb.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:uuid/uuid.dart';

UuidValue id(int n) =>
    UuidValue.fromString('${n.toString().padLeft(8, '0')}-0000-4000-8000-000000000000');

BridgeLayerGroup group(int number, int start, List<UuidValue> members,
    {UuidValue? parent}) =>
    BridgeLayerGroup(
      id: id(number),
      name: 'Group',
      parent: parent,
      stackIndex: start,
      depth: parent == null ? 0 : 1,
      passThrough: true,
      canPassThrough: true,
      retime: null,
      label: 0,
      members: members,
      inFrame: 0,
      outFrame: 100,
      visible: true,
      audible: true,
      solo: false,
      locked: false,
      effects: const [],
    );

void main() {
  test('nesting and empty groups preserve the engine order at one stack index', () {
    final folds = groupFolds(groups: [
      group(1, 0, [id(10)]),
      group(2, 0, const [], parent: id(1)),
      group(3, 0, [id(10)], parent: id(1)),
      group(4, 1, const []),
    ], folded: {});
    expect(folds.headers[0]!.map((header) => header.group.id), [id(1), id(2), id(3)]);
    expect(folds.headers[1]!.single.group.id, id(4));
    expect(folds.depthChanges, {0: 2, 1: -2});
    expect(folds.hidden, isEmpty);
  });

  test('closing a parent hides descendant headers and every layer it holds', () {
    final folds = groupFolds(groups: [
      group(1, 0, [id(10)]),
      group(2, 0, const [], parent: id(1)),
      group(3, 0, [id(10)], parent: id(1)),
      group(4, 1, const []),
    ], folded: {id(1).toString()});
    expect(folds.headers[0]!.single.group.id, id(1));
    expect(folds.headers[1]!.single.group.id, id(4));
    expect(folds.hidden, {id(10).toString()});
    expect(folds.depthChanges, isEmpty);
  });
}
