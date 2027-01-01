import 'dart:async';
import 'dart:io';

import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/l10n/strings.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/panels/caption_styles.dart';
import 'package:lumit_flutter/panels/preset_actions.dart';
import 'package:lumit_flutter/panels/preset_library.dart';
import 'package:lumit_flutter/shell/create_captions_dialog_frb.dart';
import 'package:lumit_flutter/src/rust/api/assets.dart';
import 'package:lumit_flutter/src/rust/api/captions.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/src/rust/api/transcript.dart';
import 'package:lumit_flutter/state/text_documents.dart';
import 'package:lumit_flutter/widgets/controls.dart';

import 'frb_test_support.dart';
import 'test_signal.dart';

const _words = ['One', 'two', 'three', 'four'];

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();
  setUpAll(() async {
    await initEngineForTests();
    initTestSignals();
  });
  tearDownAll(removeTestSignals);

  (
    ({LumitState state, LumitUiState uiState}),
    CompositionReference,
    LayerReference
  ) spoken() {
    final p = freshProject();
    final project = p.state.project!;
    final comp = project.newComposition(name: 'Scene');
    BridgeRational ms(int ms) => BridgeRational(num: ms, den: 1000);
    final media = project.importFootage(path: toneWavFile());
    media.setTranscript(
        transcript: BridgeTranscript(
            language: 'en',
            stream: 0,
            model: 'test',
            speakers: const [],
            words: [
          for (final (i, word) in _words.indexed)
            BridgeWord(
                text: word,
                start: ms(i * 100),
                end: ms((i + 1) * 100),
                confidence: 1,
                paragraph: i == 0)
        ]));
    comp.addFootageLayer(footage: media);
    final layer = comp.getLayers().single;
    p.uiState.setSelectedComp(comp);
    p.uiState.workspace.presetBrowser['preview'] = false;
    p.uiState.model.refresh();
    return (p, comp, layer);
  }

  Map<String, dynamic> older(Map<String, dynamic> style) {
    final look = {...style['look'] as Map<String, dynamic>};
    for (final key in const [
      'vertical',
      'orientation',
      'justify',
      'shrink',
      'indent_left',
      'indent_right',
      'indent_first',
      'space_before',
      'space_after',
    ]) {
      look.remove(key);
    }
    return {'motion': style['motion'], 'look': look};
  }

  List<String> texts(LayerReference layer) =>
      [for (final cue in layer.captions()!.cues) cue.text];

  test('an older style keeps its one word and still centres new captions',
      () async {
    final (p, comp, source) = spoken();
    final ui = p.uiState;
    final pop = captionLook(CaptionStyle.pop, height: 1080);
    final left = pop.copyWith(
        paragraph: pop.paragraph.copyWith(align: BridgeTextAlign.left));
    final style = await encodeTextStyle(left, words: 0);
    expect(style.containsKey('words'), isFalse);
    ui.workspace.pendingCaptionStyles = [
      {'name': 'Older', 'single': true, ...older(style)}
    ];
    final library = await PresetLibrary.read(ui, refresh: true);
    final saved = library.textStyles.singleWhere((s) => s.name == 'Older');
    addTearDown(() => File(saved.path!).delete());
    expect(saved.captionWords, 1);
    expect((await saved.textStyle(1080)).paragraph.align, BridgeTextAlign.left);
    expect((await saved.newCaptionStyle(1080)).paragraph.align,
        BridgeTextAlign.centre);
    final chosen = LibraryPreset('Left', 'item:left', PresetKind.text,
        data: {'style': style});
    expect((await chosen.newCaptionStyle(1080)).paragraph.align,
        BridgeTextAlign.left);

    final track = comp.createCaptions(
        source: source,
        options: BridgeCaptionOptions(
            limits: comp.captionLimitsFor(language: 'en'),
            fillers: true,
            name: 'Captions'),
        look: captionLook(CaptionStyle.plain, height: 1080));
    ui.model.refresh();
    final was = texts(track);
    expect(was, hasLength(1));
    final asked = <(String, int)>[];
    var agree = false;
    p.state.askRegroup = (style, words) async {
      asked.add((style, words));
      return agree;
    };
    Future<bool> apply(LibraryPreset item) =>
        applyLibraryPreset(p.state, ui, item,
            target: (layer: track, clip: null));
    expect(await apply(saved), isFalse);
    expect(texts(track), was);
    agree = true;
    expect(await apply(saved), isTrue);
    expect(texts(track), _words);
    expect(track.captions()!.limits.lines, 1);
    expect(track.getText()!.paragraph.align, BridgeTextAlign.left);
    expect(asked, [('Older', 1), ('Older', 1)]);
    expect(await apply(chosen), isTrue);
    expect(texts(track), _words);
    expect(asked, hasLength(2));
    p.state.project!.undo();
    expect(texts(track), was);

    final kept = await encodeTextStyle(left, words: 3);
    final three = LibraryPreset('Three', 'item:three', PresetKind.text,
        data: {'style': kept});
    ui.model.refresh();
    expect(await apply(three), isTrue);
    expect(texts(track), ['One two', 'three four']);
    expect(await encodeTextStyle(left, appearance: false, words: 3),
        isNot(contains('words')));
  });

  testWidgets('Create captions keeps its changes while presets are browsed',
      (tester) async {
    tester.view.physicalSize = const Size(900, 900);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    final (p, comp, layer) = spoken();
    comp.addFootageLayer(footage: layer.heardItems().single);
    final other = comp.getLayers().firstWhere((row) => row != layer);
    p.uiState.model.refresh();
    late BuildContext context;
    await tester.pumpWidget(hostPanel(
        size: const Size(900, 900),
        state: p.state,
        uiState: p.uiState,
        child: Builder(builder: (c) {
          context = c;
          return const SizedBox();
        })));
    Future<void> settle() async {
      await tester.runAsync(
          () => Future<void>.delayed(const Duration(milliseconds: 150)));
      await tester.pump();
    }

    Future<void> open(LayerReference source) async {
      await tester
          .runAsync(() async => unawaited(createCaptionsFrb(context, source)));
      final go = find.byKey(const ValueKey('create-captions-go'));
      for (var i = 0; i < 20 && go.evaluate().isEmpty; i++) {
        await settle();
      }
      expect(go, findsOneWidget);
    }

    int number(String id) =>
        tester.widget<BareDropdown<int>>(find.byKey(ValueKey(id))).value;
    num chars() => tester
        .widget<DragValueField>(find.byKey(const ValueKey('captions-chars')))
        .value;
    Future<void> tap(String key) async {
      await tester.tap(find.byKey(ValueKey(key)));
      await tester.pump();
    }

    await open(layer);
    expect(number('captions-lines'), 2);
    await tap('caption-style-caption:oneWord');
    expect(number('captions-lines'), 1);
    await tap('caption-style-caption:box');
    expect(number('captions-lines'), 2);
    await tap('caption-style-caption:oneWord');
    tester
        .widget<DragValueField>(find.byKey(const ValueKey('captions-chars')))
        .onChanged(20);
    await tester.pump();
    await tester.tap(find.text(l10n.presetBrowseText));
    await settle();
    expect(find.byKey(const ValueKey('create-captions-go')), findsNothing);
    expect(p.uiState.presetCategoryRequest.value, PresetKind.text.name);

    await open(other);
    expect((number('captions-lines'), chars()), (2, 42));
    await tap('create-captions-cancel');
    await open(layer);
    expect((number('captions-lines'), chars()), (1, 20));
    await tap('create-captions-cancel');
    await open(layer);
    expect((number('captions-lines'), chars()), (2, 42));

    await tap('caption-style-caption:oneWord');
    other.delete();
    await tap('create-captions-go');
    Iterable<LayerReference> made() =>
        comp.getLayers().where((row) => row.captions() != null);
    for (var i = 0; i < 20 && made().isEmpty; i++) {
      await settle();
    }
    expect(p.state.notice.value?.message, isNull);
    expect(texts(made().single), _words);
  });
}
