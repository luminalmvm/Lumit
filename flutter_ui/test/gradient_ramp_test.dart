import 'dart:convert';
import 'dart:ui' show Color;

import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/panels/gradient_ramp.dart';
import 'package:lumit_flutter/src/rust/api/assets.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/shape.dart';
import 'package:lumit_flutter/theme/theme.dart';

BridgeColourRgba _rgb(double r, double g, double b) =>
    BridgeColourRgba(r: r, g: g, b: b, a: 1);

GradientRamp _ramp({
  double middle = 50,
  List<RampStop> between = const [],
  int choice = 1,
}) =>
    GradientRamp(
      start: RampStop(position: 0, colour: _rgb(1, 0, 0), midpoint: middle),
      end: RampStop(position: 100, colour: _rgb(0, 0, 1)),
      between: between,
      choice: choice,
    );

final _rgb1 = documentColour(20, 40, 200, 255);
final _rgb2 = documentColour(250, 220, 30, 255);

List<double> _of(RampStop s) => [s.colour.r, s.colour.g, s.colour.b];

Matcher _near(List<double> v) =>
    pairwiseCompare<double, double>(v, (a, b) => (a - b).abs() < 2e-3, 'near');

void main() {
  test('colours mix in OKLab, as the engine mixes them', () {
    final (l, a, b) = oklabOf((1, 0, 0));
    expect([l, a, b], _near([0.62798, 0.22486, 0.12585]));
    final (r, g, bl) = linearOfOklab((l, a, b));
    expect([r, g, bl], _near([1, 0, 0]));
    expect(_of(_ramp().at(50)), _near([0.26373, 0.08657, 0.36282]));
    expect(_of(_ramp(choice: 3).at(50)), _near([0.5, 0, 0.5]));
    const followsProject = 0;
    expect(_ramp(choice: followsProject).mixing, oklabMixing);
  });

  test('the midpoint is where two colours are even', () {
    expect(towardNext(0.2, 20), closeTo(0.5, 1e-9));
    expect(towardNext(0.7, 70), closeTo(0.5, 1e-9));
  });

  test('a stop added to a ramp leaves its colours where they were', () {
    for (final middle in [0.0, 20.0, 50.0, 80.0, 100.0]) {
      final ramp = _ramp(middle: middle);
      final split = ramp.split(30);
      expect(split.between, hasLength(1));
      for (final at in [10.0, 25.0, 30.0, 45.0, 90.0]) {
        expect(_of(split.at(at)), _near(_of(ramp.at(at))));
      }
    }
    expect(_of(_ramp(middle: 100).at(99)), [1, 0, 0]);
  });

  test('turned round, every colour is as far from the other end', () {
    final ramp = _ramp(middle: 25, between: [
      RampStop(position: 40, colour: _rgb(0, 1, 0), midpoint: 100),
    ]);
    final back = ramp.reversed;
    for (final at in [20.0, 61.0, 75.0, 95.0]) {
      expect(_of(back.at(at)), _near(_of(ramp.at(100 - at))));
    }
    expect(back.ordered.map((s) => s.midpoint), [0, 75, 50]);
    expect(back.reversed.ordered.take(2).map((s) => s.midpoint), [25, 100]);
  });

  test('taking an end off hands its place to its neighbour', () {
    final ramp = _ramp(between: [
      RampStop(position: 70, colour: _rgb(0, 1, 0)),
      RampStop(position: 30, colour: _rgb(1, 1, 0)),
    ]);
    expect(ramp.removed(0)!.start.position, 30);
    expect(ramp.removed(1)!.end.position, 70);
    expect(ramp.removed(2)!.between.single.position, 30);
    expect(_ramp().removed(0), isNull);
    final crossed = _ramp(between: [
      RampStop(position: 40, colour: _rgb(0, 1, 0)),
      RampStop(position: 60, colour: _rgb(1, 1, 0)),
    ]).withStop(0, RampStop(position: 80, colour: _rgb(1, 0, 0)));
    expect(crossed.removed(0)!.start.position, 60);
  });

  test('stops past an end keep the engine\'s order', () {
    final ramp = _ramp(between: [
      RampStop(position: 180, colour: _rgb(1, 1, 0)),
      RampStop(position: 120, colour: _rgb(0, 1, 0)),
      RampStop(position: 40, colour: _rgb(1, 1, 1)),
    ], choice: 3);
    expect(ramp.order, [0, 4, 3, 2, 1]);
    expect(_of(ramp.at(70)), _near([0.5, 1, 0.5]));
    expect(_of(ramp.at(100)), [0, 0, 1]);
  });

  test('keys and expressions go with the colour that holds them', () {
    BridgeScalar still(double v) => BridgeScalar.static_(v);
    BridgeKeyframe at(int second, double value, double speed) => BridgeKeyframe(
        time: BridgeRational(num: second, den: 1),
        value: value,
        interpIn: BridgeSideInterp.bezier(
            BridgeBezierSide(speed: speed, influence: 30)),
        interpOut: const BridgeSideInterp.linear());
    final script =
        BridgeScalar.expression('time', BridgeExpressionLanguage.values.first);
    RampStop stop(double position, BridgeScalar red, BridgeScalar place) =>
        RampStop(
          position: position,
          colour: _rgb(0.2, 0, 0),
          stored: BridgeGradientStop(
              position: place,
              colour:
                  BridgeColour(r: red, g: still(0), b: still(0), a: still(1)),
              opacity: still(100),
              midpoint: 50),
        );
    final ramp = GradientRamp(
      start: stop(0, script, still(0)),
      end: stop(100, still(0.2), still(100)),
      between: [
        stop(20, still(0.2), BridgeScalar.keyframed([at(0, 20, 8), at(1, 40, 8)]))
      ],
    ).held;
    BridgeScalar key(BridgeScalar was, double to) => still(-1);

    final back = ramp.reversed;
    expect(back.end.written(key).colour.r, script);
    expect(back.start.written(key).colour.r, still(0.2));
    expect(back.between.single.written(key).position,
        BridgeScalar.keyframed([at(0, 80, -8), at(1, 60, -8)]));
    expect(back.reversed.between.single.written(key).position,
        ramp.between.single.stored!.position);
    final moved = ramp.between.single.copyWith(position: 30);
    expect(moved.written(key).position, still(-1));
    expect(ramp.removed(0)!.start.written(key).position,
        ramp.between.single.stored!.position);
  });

  test('a gradient goes to CSS and back', () {
    final ramp = _ramp(middle: 30, between: [
      RampStop(position: 40, colour: _rgb(0, 1, 0), opacity: 50),
    ]);
    expect(
        ramp.css,
        'linear-gradient(90deg in oklab, #FF0000 0%, 12%, '
        '#00FF0080 40%, #0000FF 100%)');
    final back = GradientRamp.fromText(ramp.css)!;
    expect(back.choice, 1);
    expect(back.start.midpoint, closeTo(30, 0.01));
    expect(back.between.single.opacity, closeTo(50, 0.3));
  });

  test('a line of colours becomes the fewest stops that follow it', () {
    List<Color> along(GradientRamp ramp) =>
        [for (var i = 0; i <= 64; i++) ramp.at(i / 64 * 100).solid];
    final two = _ramp(middle: 20).following(along(_ramp()));
    expect(two.between, isEmpty);
    expect(two.start.midpoint, 50);
    expect(_ramp(choice: 3).following(along(_ramp())).choice, 3,
        reason: 'the mixing is the gradient\'s own');
    expect(_of(two.end), _near([0, 0, 1]));
    final three = _ramp().following(along(GradientRamp(
      start: RampStop(position: 0, colour: _rgb(0.5, 0.2, 0.2)),
      end: RampStop(position: 100, colour: _rgb(0.2, 0.2, 0.5)),
      between: [RampStop(position: 37.5, colour: _rgb(0.2, 0.5, 0.2))],
      choice: 1,
    )));
    expect(three.between.single.position, 37.5);
    final hard = _ramp().following([
      for (var i = 0; i <= 64; i++) i < 32 ? _rgb1 : _rgb2,
    ]);
    expect([for (final s in hard.between) s.position], [31 / 64 * 100, 50]);
    final busy = _ramp().following([
      for (var i = 0; i <= 64; i++) i.isEven ? _rgb1 : _rgb2,
    ]);
    expect(busy.stops, hasLength(8));
  });

  test('a saved gradient keeps every number', () {
    final ramp = _ramp(middle: 12.345, choice: 3, between: [
      RampStop(
          position: 33.333, colour: _rgb(4, -0.25, 0.1), opacity: 12.5),
    ]);
    final back = GradientRamp.fromJson(jsonDecode(jsonEncode(ramp.toJson())))!;
    expect(back.toJson(), ramp.toJson());
    expect(back.between.single.colour.r, 4);
    expect(GradientRamp.fromJson({'stops': []}), isNull);
    expect(GradientRamp.fromJson('no'), isNull);
  });

  test('a number past counting costs its own row and no more', () {
    final ramp = GradientRamp.fromJson(jsonDecode('{"stops":['
        '[0,1,0,0,1,100,50],[50,1e999,0,0,1,100,50],[100,0,0,1,1,100,50]]}'))!;
    expect(ramp.between, isEmpty);
    expect(ramp.end.colour.b, 1);
  });

  test('CSS from elsewhere is read, and anything else is not', () {
    List<double>? places(String text) =>
        GradientRamp.fromText(text)?.ordered.map((s) => s.position).toList();
    expect(
        places('background: linear-gradient(to right, red, blue);'), isNull);
    expect(
        places('linear-gradient(to right, rgba(255, 0, 0, .5), #0f0, '
            'white 80%, black)'),
        [0, 40, 80, 100]);
    expect(places('linear-gradient(#f00 0% 50%, #00f 50%)'), [0, 50, 50]);
    expect(places('#264653 #2a9d8f, #e9c46a'), [0, 50, 100]);
    expect(places('linear-gradient(#f00, 30%, 60%, #00f)'), isNull);
    expect(places('#264653'), isNull);
    expect(places('some words'), isNull);
    expect(places('linear-gradient('), isNull);
    expect(places('linear-gradient(red, #fff 50%, #00f)'), isNull);
    expect(places('radial-gradient(circle at 50% 50%, #fff, #00f)'), [0, 100]);
    expect(places('#fff ${'word ' * 4000}'), isNull);
    final named = GradientRamp.fromText(
        'linear-gradient(hsl(120, 100%, 50%), oklch(62.8% 0.2577 29.23))')!;
    expect(_of(named.start), _near([0, 1, 0]));
    expect(_of(named.end), _near([1, 0, 0]));
    expect(places(''), isNull);
  });
}
