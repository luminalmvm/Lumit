import 'dart:io';
import 'dart:typed_data';

import 'package:flutter/foundation.dart' show listEquals;
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/l10n/strings.dart';
import 'package:lumit_flutter/panels/graph_panel.dart' show graphCompById;
import 'package:lumit_flutter/panels/preset_library.dart';
import 'package:lumit_flutter/panels/preset_preview_engine.dart';
import 'package:lumit_flutter/panels/template_place.dart';
import 'package:lumit_flutter/src/rust/api/comp_graph.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/library.dart';
import 'package:lumit_flutter/src/rust/api/presets/preview.dart';
import 'package:lumit_flutter/src/rust/lib.dart' show F64Array4;
import 'package:uuid/uuid.dart';

import 'frb_test_support.dart';

void main() {
  setUpAll(initEngineForTests);

  testWidgets(
      'a selection preview cannot change the edit or become a cached tile',
      (tester) async {
    final project = freshProject().state.project!;
    final comp = project.newComposition(name: 'Original');
    final original = comp.addSolidLayer();
    await tester.runAsync(() async {
      final preview = await presetStage(source: comp);
      try {
        final scene = await preview.scene(kind: PresetScene.picture);
        final copy = scene.getLayers().single;
        expect(copy.internallayerId, original.internallayerId);
        copy.addEffect(name: 'blur');
        expect(copy.getEffects(), hasLength(1));
        expect(original.getEffects(), isEmpty);
        await expectLater(
            presetImage(
                key: const Uuid().v4(), frame: 0, edge: 128, scene: scene),
            throwsA(anything));
      } finally {
        preview.dispose();
      }
    });
    project.undo();
    expect(comp.getLayers(), isEmpty);
  });

  testWidgets('the text sample carries actual word times for caption animation',
      (tester) async {
    await tester.runAsync(() async {
      final stage = await presetStage();
      try {
        final scene = await stage.scene(kind: PresetScene.text);
        final words = scene.getLayers().single.captions()!.cues.single.words;
        expect(words.map((w) => w.text).join(' '), l10n.presetPreviewDefault);
        expect(words.length, greaterThan(1));
        expect(words.any((word) => word.emphasis), isFalse);
        final sample = scene.getLayers().single;
        sample.setCueText(cue: 0, text: 'Ready for take two');
        final custom = sample.captions()!.cues.single.words;
        expect(custom.map((w) => w.text), ['Ready', 'for', 'take', 'two']);
        expect(custom.every((w) => w.start != null && w.end != null), isTrue);
        expect(custom.first.start, words.first.start);
        expect(custom.last.end, words.last.end);
        final picture = await presetImage(
            key: const Uuid().v4(), frame: 30, edge: 0, scene: scene);
        if (picture != null) {
          expect((picture.width, picture.height), (1920, 1080));
          expect(picture.rgba[3], 0);
          expect(picture.rgba.any((v) => v > 0), isTrue);
        }
        expect(
            words.every(
                (w) => !w.needsReview && w.start != null && w.end != null),
            isTrue);
      } finally {
        stage.dispose();
      }
    });
  });

  testWidgets('One word shows its first word whole, then goes on to the last',
      (tester) async {
    await tester.runAsync(() async {
      Future<int?> width(PresetSample sample, int frame) async {
        final image = await sample.image(frame);
        if (image == null) return null;
        final pixels = (await image.toByteData())!;
        final columns = [
          for (var x = 0; x < image.width; x++)
            [
              for (var y = 0; y < image.height; y++)
                pixels.getUint8((y * image.width + x) * 4 + 3)
            ].any((alpha) => alpha > 128)
        ];
        final left = columns.indexOf(true), right = columns.lastIndexOf(true);
        expect(left, greaterThan(0), reason: sample.text);
        expect(right, lessThan(image.width - 1), reason: sample.text);
        var gap = 0, widest = 0;
        for (var x = left; x < right; x++) {
          gap = columns[x] ? 0 : gap + 1;
          if (gap > widest) widest = gap;
        }
        expect(widest, lessThan(image.width ~/ 64), reason: sample.text);
        return right - left;
      }

      for (final text in ['', 'Ready for take two', 'Every ${'a ' * 18}a']) {
        final item = LibraryPreset(
            'One word', const Uuid().v4(), PresetKind.text,
            data: const {'caption': 'oneWord'}, builtIn: true);
        final sample = PresetSample(item, 256, text: text);
        addTearDown(sample.dispose);
        final still = await width(sample, item.posterFrame(text));
        final last = await width(sample, 59);
        if (still == null || last == null) return;
        expect(still, greaterThan(last * 1.2), reason: text);
      }
    });
  });

  testWidgets('no two built-in caption styles share a picture', (tester) async {
    await tester.runAsync(() async {
      final seen = <String, Uint8List>{};
      for (final item in PresetLibrary.builtInStyles) {
        final sample = PresetSample(item, 256);
        addTearDown(sample.dispose);
        final image = await sample.image(item.posterFrame(''));
        if (image == null) return;
        final pixels = (await image.toByteData())!.buffer.asUint8List();
        for (final other in seen.entries) {
          expect(listEquals(pixels, other.value), isFalse,
              reason: '${item.name} looks like ${other.key}');
        }
        seen[item.name] = pixels;
      }
      expect(seen, hasLength(8));
    });
  });

  testWidgets(
      'a saved graph carries its picture input and nested preview into another project',
      (tester) async {
    final dir = Directory.systemTemp.createTempSync('lumit-generator-');
    libraryUseHome(home: dir.path);
    addTearDown(() {
      libraryUseHome();
      dir.deleteSync(recursive: true);
    });
    final source = freshProject().state.project!;
    final preview = source.newComposition(name: 'Preview');
    preview.addSolidLayer();
    final graph = source.newNodeGraph(name: 'Look');
    final w = graph.getNodeGraph().wiring;
    final id = UuidValue.fromString(const Uuid().v4());
    graph.setNodeGraph(
      instances: graph.getNodeGraphInstances(),
      wiring: BridgeCompWiring(
        reads: w.reads,
        output: w.output,
        edges: [
          BridgeCompEdge(
              from: id, fromPort: 'output', to: w.output, toPort: 'input')
        ],
        exposed: w.exposed,
        groups: w.groups,
        inputs: [
          BridgeInputNode(
              id: id,
              input: BridgeGraphInput(
                id: 'base',
                label: 'Background',
                kind: BridgeInputKind.picture,
                preview: preview.internalid,
                default_: F64Array4(Float64List(4)),
                min: 0,
                max: 100,
                unit: BridgeUnit.raw,
              )),
        ],
        layout: [...w.layout, BridgeCompNodePosition(node: id, x: 10, y: 15)],
      ),
    );
    final dest = freshProject();
    await tester.runAsync(() async {
      final path =
          await graph.saveTemplate(name: 'Look', group: '', packFonts: false);
      final library = await PresetLibrary.read(dest.uiState);
      final entry = library.index.templates.singleWhere((t) => t.path == path);
      expect(entry.nodeGraph, isTrue);
      expect(entry.pictureInput, isTrue);
      expect(entry.controls, contains('Background'));
      final copy = await bringTemplate(dest.state, path);
      final restored = copy!.getNodeGraph().wiring;
      expect(restored.edges.single.from, restored.inputs.single.id);
      final linked = restored.inputs.single.input.preview;
      expect(linked, isNotNull);
      expect(
          graphCompById(dest.state.project, linked)?.getLayers(), hasLength(1));
    });
  });
}
