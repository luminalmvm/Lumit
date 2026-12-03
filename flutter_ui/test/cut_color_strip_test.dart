import 'dart:async';
import 'dart:typed_data';
import 'dart:ui';

import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/panels/cut_color_strip.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/footage.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/src/rust/frb_generated.dart';
import 'package:uuid/uuid.dart';

class _ColorReader extends Fake implements BridgeLibApi {
  final pages = <int>[], counts = <int>[];
  late Completer<(Uint32List, bool)> pending;

  @override
  Future<(String, double, int)?> crateApiFootageFootageReferenceColorStripInfo(
          {required FootageReference that}) async =>
      ('VOD', 60.0, 1080000);

  @override
  Future<(Uint32List, bool)> crateApiFootageFootageReferenceColorStripRun(
      {required FootageReference that,
      required String key,
      required int page,
      required int pages}) {
    this.pages.add(page);
    counts.add(pages);
    pending = Completer();
    return pending.future;
  }

  void complete(int pages, {required bool built}) {
    pending.complete(
        (Uint32List.fromList(List.filled(pages * 64, 0xff4279bc)), built));
  }
}

void main() {
  testWidgets(
      'only real colors appear, in timeline order, with a moving build edge',
      (tester) async {
    final api = _ColorReader();
    BridgeLib.initMock(api: api);
    final id = UuidValue.fromString(const Uuid().v4());
    final layer = LayerReference(
        internalprojectId: id, internalcompId: id, internallayerId: id);
    const start = BridgeRational(num: 0, den: 1),
        end = BridgeRational(num: 18000, den: 1);
    const fade = BridgeClipFade(seconds: 0, shape: BridgeClipFadeShape.fast());
    final clip = BridgeClip(
        id: id,
        source: id,
        sourceName: 'VOD',
        sourceIsComp: false,
        sourceIsSolid: false,
        audible: false,
        placeStart: start,
        placeDuration: end,
        startFrame: 0,
        endFrame: 1080000,
        startExact: 0,
        endExact: 1080000,
        retimed: false,
        retime: const BridgeScalar.static_(0),
        sourceIn: start,
        sourceOut: end,
        gainDb: 0,
        opacity: 1,
        fadeIn: fade,
        fadeOut: fade,
        effects: const [],
        fx: true,
        takes: const []);
    final strips = CutColorStrips(CutColorStore(), () {}, () {}, tester)
      ..animate = true;
    addTearDown(strips.dispose);
    void view(double start, double end) {
      strips.begin();
      strips.want(layer, clip, 0, 0, start, end, 256);
      strips.finish();
    }

    const box = Rect.fromLTWH(0, 0, 256, 16);
    Future<Uint8List> pixels({double scale = 60}) async {
      final recorder = PictureRecorder();
      strips.paint(Canvas(recorder), clip, box, box, scale);
      final picture = recorder.endRecording();
      final bytes = await tester.runAsync(() async {
        final image = await picture.toImage(256, 16);
        final bytes = (await image.toByteData(format: ImageByteFormat.rawRgba))!
            .buffer
            .asUint8List();
        image.dispose();
        return bytes;
      });
      picture.dispose();
      return bytes!;
    }

    int alpha(Uint8List bytes, int x, int y) => bytes[(256 * y + x) * 4 + 3];
    view(0, 18000);
    await tester.pump();
    view(0, 18000);
    expect(api.pages, [0]);
    api.complete(1, built: true);
    await tester.pump();
    expect(api.pages, [0, 1]);
    await tester
        .pump(); // First vsync after the asynchronous native completion.
    expect(alpha(await pixels(), 30, 8), 0);
    // At fractional zoom a page ends at x=12.8. No edge pixel should leak
    // through the mask before the reveal reaches it.
    expect(alpha(await pixels(scale: 12), 12, 15), 0);
    await tester.pump(const Duration(milliseconds: 85));
    final during = await pixels();
    expect(alpha(during, 2, 15), 255);
    expect(alpha(during, 60, 15), 0);
    expect(alpha(during, 128, 15), 0);
    // Across the moving tip, several columns of source color fade in.
    // Antialiasing just the outline would only make a single soft column.
    final translucent = [for (var x = 0; x < 60; x++) alpha(during, x, 15)]
        .where((a) => a > 12 && a < 242);
    expect(translucent.length, greaterThan(5));
    // A faster decoder supplies the next page while the first is rising.
    // The pair should share one edge, with no second island to its right.
    api.complete(1, built: true);
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 45));
    final together = await pixels();
    var seenGap = false, edge = -1;
    for (var x = 0; x < 128; x++) {
      if (alpha(together, x, 15) > 16) {
        expect(seenGap, isFalse);
        edge = x;
      } else {
        seenGap = true;
      }
    }
    expect(edge, inInclusiveRange(32, 100));
    await tester.pump(const Duration(milliseconds: 450));
    final endOfPage = await pixels();
    expect(alpha(endOfPage, 126, 0), 255);
    expect(alpha(endOfPage, 128, 15), 0);
    final fitted = await pixels(scale: 256 / 18000);
    expect(alpha(fitted, 1, 15), 0);
    // The next read comes from disk in one run. It must appear in full on
    // the first paint, even if animations are on.
    api.complete(1, built: false);
    await tester.pump();
    final warm = await pixels();
    expect(alpha(warm, 191, 0), 255);
    expect(alpha(warm, 192, 15), 0);
    expect(api.pages, [0, 1, 2, 3]);
    // The viewer gets the decoder during a scrub, then the new viewport
    // takes priority after the single outstanding request.
    strips.deferForSeek();
    view(3600, 3604);
    api.complete(1, built: true);
    await tester.pump(const Duration(milliseconds: 100));
    strips.deferForSeek();
    await tester.pump(const Duration(milliseconds: 100));
    expect(api.pages, [0, 1, 2, 3]);
    await tester.pump(const Duration(milliseconds: 100));
    expect(api.pages.last, 3600 * 60 ~/ 64);
    expect(api.pages.length, 5);
    expect(api.counts.last, 0);
    api.complete(0, built: false);
    await tester.pump();
    expect(api.pages.last, 4);
    expect(api.counts.last, greaterThan(0));
  });
}
