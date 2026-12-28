// A shape layer's size: the box its art fills.
//
// This is the one number a shape layer shares with the engine — the renderer
// sizes the raster with `shape::ShapeItem::bounds` and the Viewer draws the
// wireframe from this. If the two disagree, the box on screen is not the box
// the picture was drawn into, so both follow the same rule: the **control
// points** bound the curve, because a cubic never leaves its own control hull.

import 'dart:math' as math;
import 'dart:ui' show Rect, Size;
import 'dart:typed_data';

import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/src/rust/api/shape.dart';
import 'package:lumit_flutter/panels/layer_fold_frb.dart'
    show ShapeValue, shapeItemWith;
import 'package:lumit_flutter/panels/shape_entries.dart';
import 'package:lumit_flutter/state/layer_bounds.dart';
import 'package:uuid/uuid.dart';

void main() {
  BridgeVertex corner(double x, double y) =>
      BridgeVertex(x: x, y: y, tanInX: 0, tanInY: 0, tanOutX: 0, tanOutY: 0);

  BridgeShapeEntry item(
    List<BridgeVertex> vertices, {
    double strokeWidth = 0,
    bool stroked = false,
    bool closed = true,
    BridgeStrokeEnds? strokeEnds,
    List<BridgeScalar> dashes = const [],
  }) =>
      BridgeShapeEntry(
          depth: 0,
          kind: BridgeShapeEntryKind.item(BridgeShapeItem(
        id: UuidValue.fromString(const Uuid().v4()),
        name: 'Rectangle',
        vertices: vertices,
        closed: closed,
        fill: const BridgeColour(
            r: BridgeScalar.static_(1),
            g: BridgeScalar.static_(1),
            b: BridgeScalar.static_(1),
            a: BridgeScalar.static_(1)),
        stroke: stroked
            ? const BridgeColour(
                r: BridgeScalar.static_(0),
                g: BridgeScalar.static_(0),
                b: BridgeScalar.static_(0),
                a: BridgeScalar.static_(1))
            : null,
        strokeWidth: BridgeScalar.static_(strokeWidth),
        opacity: const BridgeScalar.static_(100),
        dashes: dashes,
        dashOffset: const BridgeScalar.static_(0),
        gradient: 0,
        gradientColour: null,
        gradientStartX: const BridgeScalar.static_(0),
        gradientStartY: const BridgeScalar.static_(0),
        gradientEndX: const BridgeScalar.static_(0),
        gradientEndY: const BridgeScalar.static_(0),
        gradientStartOpacity: const BridgeScalar.static_(100),
        gradientEndOpacity: const BridgeScalar.static_(100),
        gradientStartPosition: const BridgeScalar.static_(0),
        gradientEndPosition: const BridgeScalar.static_(100),
        gradientMidpoints: Float64List(0),
        gradientHighlight: const BridgeScalar.static_(0),
        gradientHighlightAngle: const BridgeScalar.static_(0),
        gradientStops: const [],
        gradientMixing: 0,
        combine: 0,
        hidden: false,
        fillHidden: false,
        strokeHidden: false,
        keepWidth: false,
        pathKeys: const [],
        taper: null,
        strokeEnds: strokeEnds,
      )));

  BridgeShapeEntry repeater(double copies, double stepX, {bool own = false}) =>
      BridgeShapeEntry(
      depth: 0,
      kind: BridgeShapeEntryKind.modifier(BridgeShapeModifier(
        id: UuidValue.fromString(const Uuid().v4()),
        name: 'Repeater',
        hidden: false,
        own: own,
        kind: BridgeShapeModifierKind.repeat(BridgeShapeRepeater(
          copies: BridgeScalar.static_(copies),
          offset: const BridgeScalar.static_(0),
          anchorX: const BridgeScalar.static_(0),
          anchorY: const BridgeScalar.static_(0),
          positionX: BridgeScalar.static_(stepX),
          positionY: const BridgeScalar.static_(0),
          rotation: const BridgeScalar.static_(0),
          scale: const BridgeScalar.static_(100),
          startOpacity: const BridgeScalar.static_(100),
          endOpacity: const BridgeScalar.static_(100),
        )),
      )));

  test('the art\'s own box is the layer\'s size', () {
    final size = shapeContentsBounds([
      item([corner(10, 20), corner(40, 20), corner(40, 60), corner(10, 60)]),
    ]);
    expect(size, const Size(30, 40));
  });

  test('a handle reaching outside the vertices is inside the box', () {
    final size = shapeContentsBounds([
      item([
        const BridgeVertex(
            x: 0, y: 0, tanInX: 0, tanInY: 0, tanOutX: 0, tanOutY: -20),
        corner(10, 0),
        corner(10, 10),
        corner(0, 10),
      ]),
    ]);
    expect(size!.height, 30, reason: 'the handle reaches 20 above the art');
  });

  test('a repeater below the art grows the box, and two of them multiply',
      () {
    final square = [corner(0, 0), corner(10, 0), corner(10, 10), corner(0, 10)];
    expect(shapeContentsBounds([item(square), repeater(3, 20)]),
        const Size(50, 10));
    expect(
        shapeContentsBounds([item(square), repeater(3, 20), repeater(2, 0)]),
        const Size(50, 10));
    expect(shapeContentsBounds([repeater(3, 20), item(square)]),
        const Size(10, 10));
  });

  test('an item''s own repeater grows its box alone; a global one grows all',
      () {
    final a = [corner(0, 0), corner(10, 0), corner(10, 10), corner(0, 10)];
    final b = [corner(0, 20), corner(10, 20), corner(10, 30), corner(0, 30)];
    expect(shapeContentsBounds([item(a), repeater(3, 20, own: true), item(b)]),
        const Size(50, 30));
    expect(shapeContentsBounds([item(a), item(b), repeater(3, 20, own: true)]),
        const Size(50, 30));
    final global = [item(a), item(b), repeater(2, 0, own: true), repeater(3, 20)];
    expect(global.globalStart, 3, reason: 'only the last is global');
  });

  test('an outline whose eye is off takes no room, as the engine has it', () {
    final square = [corner(0, 0), corner(10, 0), corner(10, 10), corner(0, 10)];
    final stroked = item(square, stroked: true, strokeWidth: 4);
    expect(shapeContentsBounds([stroked]), const Size(14, 14));
    final kind = stroked.kind as BridgeShapeEntryKind_Item;
    expect(
        shapeContentsBounds([
          BridgeShapeEntry(
              depth: 0,
              kind: BridgeShapeEntryKind.item(
                  shapeItemWith(kind.field0, strokeHidden: true)))
        ]),
        const Size(10, 10));
  });

  test('a Square end and a Mitre corner reach as far as the engine has them',
      () {
    BridgeStrokeEnds ends(int cap, int join) => BridgeStrokeEnds(
        cap: cap,
        join: join,
        capRoundness: const BridgeScalar.static_(0),
        mitreLimit: const BridgeScalar.static_(4));
    final reach = 20 * math.sqrt2;
    expect(
        shapeContentsRect([
          item([corner(0, 0), corner(100, 0)],
              stroked: true,
              strokeWidth: 40,
              closed: false,
              strokeEnds: ends(2, 0)),
        ]),
        Rect.fromLTRB(-reach, -reach, 100 + reach, reach));
    expect(
        shapeContentsRect([
          item([corner(0, 0), corner(100, 0), corner(100, 100), corner(0, 100)],
              stroked: true, strokeWidth: 40, strokeEnds: ends(1, 1)),
        ]),
        const Rect.fromLTRB(-80, -80, 180, 180));
  });

  test('changing a dash keeps the rest of its pattern', () {
    BridgeScalar still(double v) => BridgeScalar.static_(v);
    List<double> changed(List<double> dashes, ShapeValue value) {
      final made = item([corner(0, 0), corner(9, 0)],
              dashes: [for (final d in dashes) still(d)])
          .kind as BridgeShapeEntryKind_Item;
      return [
        for (final d
            in shapeItemWith(made.field0, value: value, to: still(9)).dashes)
          (d as BridgeScalar_Static).field0,
      ];
    }

    expect(changed([5, 3, 1, 3], ShapeValue.dash), [9, 3, 1, 3]);
    expect(changed([5, 3, 1, 3], ShapeValue.gap), [5, 9, 1, 3]);
    expect(changed([5], ShapeValue.dash), [9, 5]);
    expect(changed([], ShapeValue.gap), [0, 9]);
  });

  test('a modifier goes under every shape its shape is combined with', () {
    BridgeShapeEntry square([int combine = 0]) {
      final e = item([corner(0, 0), corner(9, 0), corner(9, 9)]);
      return BridgeShapeEntry(
          depth: 0,
          kind: BridgeShapeEntryKind.item(shapeItemWith(
              (e.kind as BridgeShapeEntryKind_Item).field0,
              combine: combine)));
    }

    final cut = [square(), square(2)];
    final [a, b] = [for (final e in cut) shapeEntryId(e)];
    final trim = repeater(2, 5, own: true);
    final dressed = cut.insertedAfter(a, trim.kind);
    List<UuidValue> ids(List<BridgeShapeEntry> e) =>
        [for (final x in e) shapeEntryId(x)];
    expect(ids(dressed), [a, b, shapeEntryId(trim)]);
    expect(ids(dressed.without(b)), [a, shapeEntryId(trim)]);
    final boxed = cut.grouped(a, 'Group');
    expect([for (final e in boxed) e.depth], [0, 1, 1]);
    final last = [square(), repeater(2, 5)];
    expect(last.movedKeepingGlobals(shapeEntryId(last.first), 1), same(last));
  });
}
