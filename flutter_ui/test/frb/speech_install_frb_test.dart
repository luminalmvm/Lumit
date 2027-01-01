// The window that offers the speech models when one is missing.
//
// The catalogue is made here, so nothing reaches the network. The engine reads
// each manifest and says what the model hears, which is the half worth testing:
// the list, its languages and the set ticked for a recording all come from it.

import 'dart:convert';
import 'dart:io' show Directory, File;

import 'package:crypto/crypto.dart' as crypto;
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/l10n/strings.dart';
import 'package:lumit_flutter/shell/speech_install_dialog_frb.dart';
import 'package:lumit_flutter/src/rust/api/addons.dart';
import 'package:lumit_flutter/src/rust/api/transcript.dart';
import 'package:lumit_flutter/state/addons.dart';
import 'package:lumit_flutter/widgets/controls.dart';

import 'frb_test_support.dart';

const _whisper = {
  'arch': 'whisper',
  'encoder': 'encoder.onnx',
  'decoder': 'decoder.onnx',
  'tokenizer': 'tokenizer.json',
  'generation': 'generation.json',
  'config': 'config.json',
  'vad': 'vad.onnx',
  'voices': 'voices.onnx',
  'features': 'input_features',
  'hidden': 'last_hidden_state',
  'input_ids': 'input_ids',
  'encoder_states': 'encoder_hidden_states',
  'use_cache': 'use_cache_branch',
  'past': 'past_key_values',
  'present': 'present',
  'logits': 'logits',
  'cross_attentions': 'cross_attentions',
  'vad_input': 'input',
  'vad_state': 'state',
  'vad_rate': 'sr',
  'vad_output': 'output',
  'vad_state_out': 'stateN',
  'voices_input': 'x',
  'voices_output': 'embedding',
};

final _body = utf8.encode('a model');

Map<String, Object?> _pack(String id, String name, int size, String task,
        Map<String, Object?> model, {List<String>? files}) =>
    {
      'format': 1,
      'id': id,
      'kind': task.isEmpty ? 'runtime' : 'model',
      'name': name,
      'version': '1.0',
      'licence': 'MIT',
      'size': size,
      'requires': task.isEmpty ? <String>[] : ['runtime'],
      'platforms': {
        'any': {
          'downloads': [
            for (final file in files ?? ['$id.onnx'])
              {
                'url': 'https://example.invalid/$file',
                'sha256': crypto.sha256.convert(_body).toString(),
                'size': _body.length,
                'unpack': 'file',
                'dest': file,
              }
          ],
        },
      },
      if (task.isNotEmpty) 'model': {'task': task, ...model},
    };

final _catalogue = jsonEncode({
  'format': 1,
  'addons': [
    _pack('cohere-transcribe-2', 'Cohere Transcribe 2.0', 7, 'speech',
        {'arch': 'cohere', 'nano': false, 'weights': 'q4'}),
    _pack('gigaam-v4', 'GigaAM v4', 7, 'speech', {'arch': 'giga-am'}),
    _pack('nemotron-align-v2', 'Nemotron Word Alignment', 7, 'alignment',
        {'arch': 'nemotron'}),
    _pack('omni-align-300m', 'Omnilingual CTC 300M v2', 7, 'alignment',
        {'arch': 'omni-align'}),
    _pack('nemotron-diarization', 'Speaker Diarization', 7, 'diarization',
        {'arch': 'diarization'}),
    _pack('qwen3-asr-1-7b', 'Qwen3 ASR 1.7B', 7, 'speech',
        {'arch': 'qwen-large'}),
    _pack('whisper-small', 'Whisper Small', 7, 'speech',
        {..._whisper, 'translates': true}),
  ],
});

BridgeTranscribeOptions _options(
        {String language = '',
        String model = '',
        String? aligner,
        int speakers = 1,
        bool translate = false}) =>
    BridgeTranscribeOptions(
      model: model,
      aligner: aligner,
      language: language,
      speakers: speakers,
      translate: translate,
      speakerName: '',
      vocabulary: '',
      restart: false,
    );

void main() {
  setUpAll(initEngineForTests);

  final asked = <String>[];
  late bool? closed;
  int? free;
  late Directory scratch;

  setUp(() {
    free = null;
    scratch = Directory.systemTemp.createTempSync('lumit-speech');
  });
  tearDown(() => scratch.deleteSync(recursive: true));

  AddonService service() => AddonService(
        list: () => const [],
        install: (manifest, files) async =>
            asked.add((jsonDecode(manifest) as Map)['id'] as String),
        remove: (_) {},
        runtime: () => const RuntimeStatus(state: RuntimeState.present),
        folder: () => scratch.path,
        space: () async => free,
        fetch: (_) async => _catalogue,
        download: (url, into, {required onProgress, required cancelled}) async {
          into.writeAsBytesSync(_body);
          onProgress(_body.length, _body.length);
        },
      );

  Future<void> open(WidgetTester tester, BridgeTranscribeOptions options) async {
    asked.clear();
    closed = null;
    tester.view.physicalSize = const Size(900, 900);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.reset);
    final p = freshProject();
    final addons = service();
    await tester.runAsync(addons.check);
    await tester.pumpWidget(hostPanel(
      child: Center(
        child: SpeechInstallBody(
            service: addons, options: options, onClose: (ok) => closed = ok),
      ),
      state: p.state,
      uiState: p.uiState,
      size: const Size(900, 900),
    ));
    await tester.pumpAndSettle();
  }

  Finder tick(String id) => find.byKey(ValueKey('speech-install-tick-$id'));
  bool on(WidgetTester tester, String id) =>
      tester.widget<HouseCheckbox>(tick(id)).value;
  Set<String> ticked(WidgetTester tester) => {
        for (final box
            in tester.widgetList<HouseCheckbox>(find.byType(HouseCheckbox)))
          if (box.value)
            (box.key as ValueKey<String>)
                .value
                .replaceFirst('speech-install-tick-', '')
      };
  HouseButton go(WidgetTester tester) => tester
      .widget<HouseButton>(find.byKey(const ValueKey('speech-install-go')));

  testWidgets('lists every model, with the best set for the recording ticked',
      (tester) async {
    await open(tester,
        _options(language: 'en', aligner: 'nemotron-align-v2', speakers: 0));
    expect(find.byType(HouseCheckbox), findsNWidgets(7));
    expect(ticked(tester), {
      'cohere-transcribe-2',
      'nemotron-align-v2',
      'nemotron-diarization',
    });
    expect(go(tester).onPressed, isNotNull);
  });

  testWidgets('one speaker needs no speaker model', (tester) async {
    await open(tester, _options(language: 'ru', model: 'gigaam-v4'));
    expect(ticked(tester), {'gigaam-v4'});
  });

  testWidgets('each model opens to the languages it hears', (tester) async {
    await open(tester, _options(language: 'en'));
    expect(find.text('Русский'), findsNothing);
    await tester.tap(
        find.byKey(const ValueKey('speech-install-languages-gigaam-v4')));
    await tester.pumpAndSettle();
    expect(find.text('Русский'), findsOneWidget);
    expect(find.text('English'), findsOneWidget);
    expect(find.text('2 languages'), findsOneWidget);
    // Told apart by voice, so there is no language to list.
    expect(
        find.byKey(const ValueKey(
            'speech-install-languages-nemotron-diarization')),
        findsNothing);
    await tester.tap(
        find.byKey(const ValueKey('speech-install-languages-gigaam-v4')));
    await tester.pumpAndSettle();
    expect(find.text('Русский'), findsNothing);
  });

  testWidgets('a model that times no words brings one that does',
      (tester) async {
    await open(tester, _options(language: 'ru', model: 'gigaam-v4'));
    await tester.tap(tick('qwen3-asr-1-7b'));
    await tester.pumpAndSettle();
    expect(ticked(tester), {'gigaam-v4', 'qwen3-asr-1-7b', 'nemotron-align-v2'});

    await tester.tap(tick('omni-align-300m'));
    await tester.tap(tick('nemotron-align-v2'));
    await tester.pumpAndSettle();
    expect(on(tester, 'qwen3-asr-1-7b'), isTrue,
        reason: 'the other one times its words');

    await tester.tap(tick('omni-align-300m'));
    await tester.pumpAndSettle();
    expect(ticked(tester), {'gigaam-v4'});
  });

  testWidgets('an installed Qwen model asks only for the timing it lacks',
      (tester) async {
    const id = 'qwen3-asr-1-7b';
    const files = [
      'encoder.onnx',
      'decoder.onnx',
      'pieces.json',
      'silero_vad.onnx',
    ];
    final file = File('${scratch.path}/part')..writeAsBytesSync(_body);
    await tester.runAsync(() => addonInstall(
        manifest: jsonEncode(_pack(
            id, 'Qwen3 ASR 1.7B', 7, 'speech', {'arch': 'qwen-large'},
            files: files)),
        files: [for (final _ in files) file.path]));
    addTearDown(() => addonRemove(id: id));

    await open(tester, _options(language: 'en', model: id));
    expect(tester.widget<HouseCheckbox>(tick(id)).onChanged, isNull);
    expect(ticked(tester), {id, 'nemotron-align-v2'});
    expect(go(tester).onPressed, isNotNull);
  });

  testWidgets('a Qwen recording needs timing for its own language',
      (tester) async {
    await open(tester, _options(language: 'fa', model: 'qwen3-asr-1-7b'));
    expect(ticked(tester), {'qwen3-asr-1-7b', 'omni-align-300m'});
    await tester.tap(tick('nemotron-align-v2'));
    await tester.tap(tick('omni-align-300m'));
    await tester.pumpAndSettle();
    expect(go(tester).onPressed, isNull);
  });

  testWidgets('says when nothing ticked hears the recording', (tester) async {
    await open(tester, _options(language: 'he'));
    expect(ticked(tester), {'whisper-small'});
    await tester.tap(tick('whisper-small'));
    await tester.tap(tick('gigaam-v4'));
    await tester.pumpAndSettle();
    expect(find.text('Nothing ticked hears עברית'), findsOneWidget);
    expect(go(tester).onPressed, isNull);
  });

  testWidgets('a translation ticks the model that writes English',
      (tester) async {
    await open(tester, _options(language: 'fr', translate: true));
    expect(ticked(tester), {'whisper-small'});
    await tester.tap(tick('whisper-small'));
    await tester.tap(tick('cohere-transcribe-2'));
    await tester.pumpAndSettle();
    expect(find.text('Nothing ticked translates into English'), findsOneWidget);
  });

  testWidgets('says when the disk has no room for what is ticked',
      (tester) async {
    free = _body.length;
    await open(tester, _options(language: 'ru', model: 'gigaam-v4'));
    expect(go(tester).onPressed, isNotNull);
    await tester.tap(tick('cohere-transcribe-2'));
    await tester.pumpAndSettle();
    expect(find.text(l10n.remoteWhyNoSpace), findsOneWidget);
    expect(go(tester).onPressed, isNull);
  });

  testWidgets('installs what is ticked and nothing else', (tester) async {
    await open(tester, _options(language: 'en', aligner: 'nemotron-align-v2'));
    await tester.tap(tick('gigaam-v4'));
    await tester.pumpAndSettle();
    await tester.runAsync(() async {
      go(tester).onPressed!();
      for (var i = 0; i < 200 && closed == null; i++) {
        await Future<void>.delayed(const Duration(milliseconds: 10));
      }
    });
    await tester.pumpAndSettle();
    expect(asked.toSet(),
        {'cohere-transcribe-2', 'gigaam-v4', 'nemotron-align-v2'});
    expect(closed, isTrue);
  });
}
