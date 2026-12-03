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

BridgeClip _clip(UuidValue id, UuidValue source,
    {int trim = 0, int at = 0, int seconds = 18000}) {
  const fade = BridgeClipFade(seconds: 0, shape: BridgeClipFadeShape.fast());
  return BridgeClip(
      id: id,
      source: source,
      sourceName: 'VOD',
      sourceIsComp: false,
      sourceIsSolid: false,
      audible: false,
      placeStart: BridgeRational(num: at, den: 1),
      placeDuration: BridgeRational(num: seconds, den: 1),
      startFrame: at * 60,
      endFrame: (at + seconds) * 60,
      startExact: at * 60.0,
      endExact: (at + seconds) * 60.0,
      retimed: false,
      retime: const BridgeScalar.static_(0),
      sourceIn: BridgeRational(num: trim, den: 1),
      sourceOut: BridgeRational(num: trim + seconds, den: 1),
      gainDb: 0,
      opacity: 1,
      fadeIn: fade,
      fadeOut: fade,
      effects: const [],
      fx: true,
      takes: const []);
}

void main() {
  final api = _ColorReader();
  setUpAll(() => BridgeLib.initMock(api: api));
  setUp(() {
    api.pages.clear();
    api.counts.clear();
  });
  testWidgets('a split and slip paint the current source on the first frame',
      (tester) async {
    final id = UuidValue.fromString(const Uuid().v4());
    final layer = LayerReference(
        internalprojectId: id, internalcompId: id, internallayerId: id);
    final clip = _clip(id, id, seconds: 3);
    final split = _clip(UuidValue.fromString(const Uuid().v4()), id,
        trim: 1, at: 1, seconds: 2);
    final slipped = _clip(id, id, trim: 2, seconds: 3);
    final strips = CutColorStrips(CutColorStore(), () {}, () {}, tester);
    addTearDown(strips.dispose);
    void schedule(List<BridgeClip> clips) {
      strips.begin();
      for (final c in clips) {
        strips.want(layer, c, 0, 0, 0, 3, 180);
      }
      strips.finish();
    }

    Future<List<int>> rgb(BridgeClip c) async {
      const box = Rect.fromLTWH(0, 0, 60, 8);
      final recorder = PictureRecorder();
      expect(strips.paint(Canvas(recorder), layer, c, box, box, 60), isTrue);
      final picture = recorder.endRecording();
      final bytes = await tester.runAsync(() async {
        final image = await picture.toImage(60, 8);
        final data = (await image.toByteData(format: ImageByteFormat.rawRgba))!;
        image.dispose();
        return data.buffer.asUint8List(20 * 4, 4).toList();
      });
      picture.dispose();
      return bytes!;
    }

    schedule([clip]);
    await tester.pump();
    schedule([clip]);
    // The disk hit arrives while an edit is being prepared. All three
    // ranges are now resident, with a different color every second.
    api.pending.complete((
      Uint32List.fromList(List.generate(64 * 3,
          (i) => [0xffff0000, 0xff00ff00, 0xff0000ff][(i ~/ 60).clamp(0, 2)])),
      false
    ));
    await tester.pump();
    final reads = api.pages.length;
    expect(await rgb(clip), [255, 0, 0, 255]);
    // Flutter paints the updated model before the post-frame want() pass.
    expect(await rgb(slipped), [0, 0, 255, 255]);
    expect(await rgb(split), [0, 255, 0, 255]);
    schedule([slipped, split]);
    expect(await rgb(slipped), [0, 0, 255, 255]);
    expect(await rgb(clip), [255, 0, 0, 255]); // Undo at the same zoom.
    expect(api.pages.length, reads);
  });

  testWidgets('a pending disk read repaints the slipped range at rest',
      (tester) async {
    final id = UuidValue.fromString(const Uuid().v4());
    final layer = LayerReference(
        internalprojectId: id, internalcompId: id, internallayerId: id);
    final original = _clip(id, id, seconds: 1);
    final slipped = _clip(id, id, trim: 64, seconds: 1);
    var paints = 0;
    final strips =
        CutColorStrips(CutColorStore(), () {}, () => paints++, tester);
    addTearDown(strips.dispose);
    void schedule(BridgeClip c) {
      strips.begin();
      strips.want(layer, c, 0, 0, 0, 1, 60);
      strips.finish();
    }

    bool hasInk() {
      const box = Rect.fromLTWH(0, 0, 60, 8);
      final recorder = PictureRecorder();
      final drawn =
          strips.paint(Canvas(recorder), layer, slipped, box, box, 60);
      recorder.endRecording().dispose();
      return drawn;
    }

    schedule(original);
    await tester.pump();
    schedule(original);
    schedule(slipped);
    expect(hasInk(), isFalse);
    api.complete(1, built: false); // The earlier read finishes after the edit.
    await tester.pump();
    expect(api.pages.last, 60);
    expect(api.counts.last, 0);
    final before = paints;
    api.complete(1, built: false);
    await tester.pump();
    expect(paints, greaterThan(before));
    expect(hasInk(), isTrue);
  });

  testWidgets(
      'only real colors appear, in timeline order, with a moving build edge',
      (tester) async {
    final id = UuidValue.fromString(const Uuid().v4());
    final layer = LayerReference(
        internalprojectId: id, internalcompId: id, internallayerId: id);
    final clip = _clip(id, id);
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
      strips.paint(Canvas(recorder), layer, clip, box, box, scale);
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
    // A scrub may restore known colors immediately. A disk miss must leave
    // the decoder with the viewer until the most recent seek settles.
    strips.deferForSeek();
    view(3600, 3604);
    api.complete(1, built: true);
    await tester.pump(const Duration(milliseconds: 100));
    expect(api.pages.last, 3600 * 60 ~/ 64);
    expect(api.counts.last, 0);
    api.complete(0, built: false);
    await tester.pump();
    strips.deferForSeek();
    await tester.pump(const Duration(milliseconds: 100));
    expect(api.pages.length, 5);
    await tester.pump(const Duration(milliseconds: 100));
    expect(api.pages.last, 4);
    expect(api.counts.last, greaterThan(0));
  });
}
