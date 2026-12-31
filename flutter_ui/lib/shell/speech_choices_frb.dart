import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/src/rust/api/transcript.dart';

import '../l10n/strings.dart';
import '../theme/theme.dart';
import 'dialog_frame.dart';

class SpeechChoices {
  final Map<String, BridgeSpeechRoute> _routes;
  final bool compact;
  late BridgeSpeechRoute _route;
  late String model;
  late String aligner;

  SpeechChoices(
      List<BridgeSpeechRoute> routes, String language, String preference)
      : _routes = {for (final route in routes) route.language: route},
        compact = preference == 'nano' {
    selectLanguage(language);
  }

  String get language => _route.language;

  void selectLanguage(String code) {
    _route = _routes[code] ?? _routes['']!;
    model = compact ? _route.compact : _route.models.first;
    aligner = _route.aligners.first;
  }

  void restore(String held, String? timing) {
    if (_route.models.contains(held)) model = held;
    if (_aligners.contains(timing)) aligner = timing!;
  }

  bool supports(String code) => _routes.containsKey(code);

  List<String> get _aligners => [
        ..._route.aligners,
        if (_route.nativeModels.contains(model)) 'native',
      ];

  String _name(String id) => switch (id) {
        'cohere-transcribe-2' => l10n.speechCohere,
        'cohere-transcribe-2-nano' => l10n.speechCohereNano,
        'gigaam-v4' => l10n.speechGiga,
        'orukeet' => l10n.speechOrukeet,
        'qwen3-asr-1-7b' => l10n.speechQwenLarge,
        'qwen3-asr-0-6b' => l10n.speechQwenSmall,
        'qwen3-align-ultra' => l10n.speechUltra,
        'omni-align-300m' => l10n.speechOmni,
        'nemotron-align-v2' => l10n.speechNemotron,
        'native' => l10n.speechNative,
        _ => id,
      };

  List<Widget> rows(
      LumitTheme t, Widget Function(String, Widget) row, StateSetter update) {
    Widget picker(String key, String selected, List<String> available,
            Iterable<String> all, ValueChanged<String> choose) =>
        dialogDropdown<String>(
          t,
          id: key,
          value: selected,
          options: {...available, ...all}.toList(),
          label: (id) {
            if (id == available.first) {
              return available.length == 1
                  ? l10n.speechOnlyMatch(_name(id))
                  : l10n.speechRecommended(_name(id));
            }
            if (id == _route.compact && available.contains(id)) {
              return l10n.speechCompactChoice(_name(id));
            }
            return _name(id);
          },
          disabledReason: (id) => available.contains(id)
              ? null
              : id == 'native'
                  ? l10n.speechNeedsAligner
                  : language.isEmpty
                      ? l10n.speechPickLanguage
                      : l10n.speechUnavailable,
          onChanged: (id) => update(() => choose(id)),
        );
    return [
      row(
          l10n.speechRecognitionModel,
          picker('transcript-model', model, _route.models,
              _routes.values.expand((r) => r.models), (v) {
            model = v;
            if (!_aligners.contains(aligner)) aligner = _route.aligners.first;
          })),
      row(
          l10n.speechWordTiming,
          picker(
              'transcript-aligner',
              aligner,
              _aligners,
              [..._routes.values.expand((r) => r.aligners), 'native'],
              (v) => aligner = v)),
    ];
  }
}
