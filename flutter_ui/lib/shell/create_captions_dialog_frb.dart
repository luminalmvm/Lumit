import 'dart:async';

import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/src/rust/api/cut/transcript.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/src/rust/api/captions.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/footage.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/src/rust/api/streams.dart';
import 'package:lumit_flutter/src/rust/api/transcript.dart';
import 'package:provider/provider.dart';
import 'package:uuid/uuid.dart' show UuidValue;

import '../l10n/strings.dart';
import '../panels/audio_streams_menu_frb.dart' show audioStreamLabel;
import '../panels/caption_layers.dart';
import '../panels/caption_styles.dart';
import '../panels/preset_library.dart';
import '../panels/effects_presets_panel_frb.dart' show TextStylePicker, browseTextPresets;
import '../state/file_dialogs.dart';
import '../state/workspace.dart';
import '../theme/theme.dart';
import '../widgets/controls.dart';
import 'dialog_frame.dart';
import 'speech_install_dialog_frb.dart';
import 'speech_choices_frb.dart';

Widget captionPunctuation(int value, ValueChanged<int> change,
    {bool removal = false}) {
  final marks = [
    '.',
    ',',
    '?',
    '!',
    ':',
    ';',
    '…',
    '—',
    if (removal) ...['“”', '’', '()']
  ];
  return Row(
    children: [
      for (final (i, mark) in marks.indexed) ...[
        if (i > 0) const SizedBox(width: 2),
        Flexible(
          child: SizedBox(
            width: 25,
            height: dialogControlHeight,
            child: HouseButton(
              active: value & (1 << i) != 0,
              small: true,
              padding: EdgeInsets.zero,
              onPressed: () => change(value ^ (1 << i)),
              child: Text(mark),
            ),
          ),
        ),
      ],
    ],
  );
}

class CaptionPunctuationRemoval extends StatefulWidget {
  const CaptionPunctuationRemoval(this.value, this.onChanged, {super.key});

  final int value;
  final ValueChanged<int> onChanged;

  @override
  State<CaptionPunctuationRemoval> createState() =>
      _CaptionPunctuationRemovalState();
}

class _CaptionPunctuationRemovalState extends State<CaptionPunctuationRemoval> {
  int _last = 0x7ff & ~(1 << 9);

  @override
  Widget build(BuildContext context) => Row(
        children: [
          HouseToggle(
            value: widget.value != 0,
            onChanged: (on) {
              if (!on) _last = widget.value;
              widget.onChanged(on ? _last : 0);
            },
          ),
          if (widget.value != 0) ...[
            const SizedBox(width: 8),
            Expanded(
                child: captionPunctuation(widget.value, widget.onChanged,
                    removal: true)),
          ],
        ],
      );
}

class CaptionSettings {
  /// A language code, or empty to have it heard.
  final String language;

  /// Nought tells the voices apart, one is one speaker, more is that many.
  final int speakers;
  final bool separateOverlap;
  final String style;
  final BridgeCaptionLimits limits;
  final bool fillers;
  final String vocabulary;
  final bool translate;
  final String model;
  final String? aligner;

  const CaptionSettings({
    required this.language,
    required this.speakers,
    this.separateOverlap = true,
    required this.style,
    required this.limits,
    required this.fillers,
    required this.vocabulary,
    required this.translate,
    this.model = '',
    this.aligner,
  });

  factory CaptionSettings.remembered(
      Workspace workspace, CompositionReference comp) {
    final j = workspace.captionSettings;
    final language = j['language'] is String ? j['language'] as String : '';
    var usual = _usual(comp, language);
    int number(String key, int fallback) =>
        (j[key] as num?)?.toInt() ?? fallback;
    return CaptionSettings(
      language: language,
      speakers: number('speakers', 0),
      separateOverlap: j['separate_overlap'] != false,
      style:
          j['style'] is String ? j['style'] as String : CaptionStyle.plain.name,
      limits: usual.copyWith(
        charsPerLine: number('chars_per_line', usual.charsPerLine),
        lines: number('lines', usual.lines),
        words: number('words', usual.words),
        splitPunctuation: number('split_punctuation', usual.splitPunctuation),
        removePunctuation: number('remove_punctuation', 0) & 0x7ff,
        minDurationMs: number('shortest_ms', usual.minDurationMs),
        maxDurationMs: number('longest_ms', usual.maxDurationMs),
        gapFrames: number('gap_frames', usual.gapFrames),
        fillGapsUpToMs: number('fill_gaps_up_to_ms', usual.fillGapsUpToMs),
        pauseMs: number('pause_ms', usual.pauseMs),
        balanceLines: j['balance_lines'] as bool? ?? usual.balanceLines,
        readingSpeed: number('reading_speed', usual.readingSpeed),
        speakerLabels:
            BridgeSpeakerLabels.values.asNameMap()[j['speaker_labels']] ??
                usual.speakerLabels,
      ),
      fillers: j['fillers'] == true,
      vocabulary: j['vocabulary'] is String ? j['vocabulary'] as String : '',
      translate: j['translate'] == true,
    );
  }

  Map<String, dynamic> toJson() => {
        'language': language,
        'speakers': speakers,
        'separate_overlap': separateOverlap,
        'style': style,
        'chars_per_line': limits.charsPerLine,
        'lines': limits.lines,
        'words': limits.words,
        'split_punctuation': limits.splitPunctuation,
        'remove_punctuation': limits.removePunctuation,
        'shortest_ms': limits.minDurationMs,
        'longest_ms': limits.maxDurationMs,
        'gap_frames': limits.gapFrames,
        'fill_gaps_up_to_ms': limits.fillGapsUpToMs,
        'pause_ms': limits.pauseMs,
        'balance_lines': limits.balanceLines,
        'reading_speed': limits.readingSpeed,
        'speaker_labels': limits.speakerLabels.name,
        'fillers': fillers,
        'vocabulary': vocabulary,
        'translate': translate,
      };

  BridgeTranscribeOptions transcribe({int? stream}) => BridgeTranscribeOptions(
        model: model,
        aligner: aligner,
        language: language,
        speakers: speakers,
        separateOverlap: separateOverlap,
        stream: stream,
        translate: translate,
        speakerName: l10n.captionsSpeakerName('{n}'),
        vocabulary: vocabulary,
      );
}

BridgeTranscribeOptions rememberedTranscribeOptions(Workspace workspace) {
  final j = workspace.captionSettings;
  return BridgeTranscribeOptions(
    language: j['language'] is String ? j['language'] as String : '',
    separateOverlap: j['separate_overlap'] != false,
    speakers: (j['speakers'] as num?)?.toInt() ?? 0,
    translate: j['translate'] == true,
    speakerName: l10n.captionsSpeakerName('{n}'),
    vocabulary: j['vocabulary'] is String ? j['vocabulary'] as String : '',
  );
}

BridgeCaptionLimits _usual(CompositionReference comp, String language) {
  try {
    return comp.captionLimitsFor(language: language);
  } catch (_) {
    return const BridgeCaptionLimits(
      charsPerLine: 42,
      lines: 2,
      words: 0,
      minDurationMs: 700,
      maxDurationMs: 7000,
      gapFrames: 2,
      fillGapsUpToMs: 0,
      readingSpeed: 17,
      splitOnSpeaker: true,
      splitPunctuation: 0x4d,
      removePunctuation: 0,
      pauseMs: 1500,
      balanceLines: true,
      speakerLabels: BridgeSpeakerLabels.off,
    );
  }
}

bool _heard(FootageReference item) {
  try {
    return item.hasTranscript();
  } catch (_) {
    return false;
  }
}

Future<void> captionsFromDialogue(BuildContext context) async {
  final ui = context.read<LumitUiState>();
  final comp = ui.selectedComp;
  if (comp == null) return;
  await createCaptionsFrb(context, null);
}

typedef _Answer = (CaptionSettings, int?);

final _browsing = Expando<Map<UuidValue, _Answer>>();

Future<void> createCaptionsFrb(
    BuildContext context, LayerReference? source) async {
  final app = context.read<LumitState>();
  final ui = context.read<LumitUiState>();
  final comp = ui.selectedComp;
  if (comp == null) return;
  final styles = await textPresets(app, ui);
  if (!context.mounted || ui.selectedComp != comp) return;
  List<FootageReference> heard;
  try {
    if (source == null) {
      final page = await comp.cutTranscript(
          look: const BridgeSpokenLook(pauseMs: 0, showRemoved: false));
      if (!context.mounted || ui.selectedComp != comp) return;
      heard = page.items.where(_heard).toList();
      if (heard.isEmpty) heard = page.untranscribed;
    } else {
      heard = source.heardItems();
    }
  } catch (_) {
    heard = const [];
  }
  if (heard.isEmpty) {
    app.postNotice(l10n.captionsNoSound, error: true);
    return;
  }
  final unheard = [
    for (final item in heard)
      if (!_heard(item)) item,
  ];
  var languages = const <BridgeLanguage>[];
  var ready = const BridgeSpeechReady(
      runtime: false, pack: false, speakers: false, translates: false);
  var streams = const <BridgeAudioStream>[];
  try {
    languages = transcriptionLanguages();
    ready = speechReady();
    if (unheard.isNotEmpty) streams = unheard.first.audioStreams();
  } catch (_) {}
  String sourceName;
  try {
    sourceName = source?.getName() ?? l10n.panelTranscript;
  } catch (_) {
    sourceName = '';
  }
  final routes = unheard.isEmpty ? const <BridgeSpeechRoute>[] : speechRoutes();
  final browsing = _browsing[ui] ??= {};
  final clip = source?.internallayerId ?? comp.internalid;
  final left = browsing.remove(clip);
  final answer = await showLumitModal<_Answer>(
    context: context,
    id: 'create-captions',
    builder: (close) => CreateCaptionsBody(
      subject: sourceName,
      start: left?.$1 ?? CaptionSettings.remembered(ui.workspace, comp),
      stream: left?.$2,
      usual: (language) => _usual(comp, language),
      ui: ui,
      styles: styles,
      languages: languages,
      routes: routes,
      hears: unheard.isNotEmpty,
      ready: ready,
      streams: streams,
      onClose: close,
      onBrowse: (settings) {
        browsing[clip] = settings;
        close(null);
        browseTextPresets(ui);
      },
    ),
  );
  if (answer == null) return;
  final (settings, stream) = answer;
  ui.workspace.setCaptionSettings(settings.toJson());
  if (unheard.isNotEmpty) {
    if (app.transcription.running) {
      app.postNotice(l10n.captionsHearingBusy, error: true);
      return;
    }
    if (!context.mounted) return;
    final outcome = await transcribeWithPrompt(
      context,
      unheard,
      settings.transcribe(stream: stream),
      configured: true,
    );
    if (outcome == null || outcome.cancelled) return;
    if (!unheard.every(_heard)) {
      app.postNotice(l10n.transcriptFailed, error: true);
      return;
    }
  }
  var language = '';
  try {
    language = heard.first.transcript()?.language ?? '';
  } catch (_) {}
  if (language.isEmpty) language = settings.language;
  final named = languages.where((l) => l.code == language).firstOrNull?.name;
  final choice = chosenTextPreset(styles, settings.style);
  try {
    final options = BridgeCaptionOptions(
      limits: settings.limits,
      name: named == null
          ? l10n.captionsLayerName
          : l10n.captionsLayerNamed(named),
      fillers: settings.fillers,
    );
    final look = await choice.newCaptionStyle(comp.getSettings().height);
    if (ui.selectedComp != comp) return;
    final layer = source != null
        ? comp.createCaptions(source: source, options: options, look: look,
            placement: choice.textPlacement)
        : await comp.createScopedCaptions(
            rows: const [],
            clips: const [],
            region: null,
            options: options,
            look: look,
            placement: choice.textPlacement);
    _landed(app, ui, comp, layer, choice);
  } catch (error) {
    app.postNotice(l10n.captionsCreateFailed, error: true, cause: error);
  }
}

void _landed(LumitState app, LumitUiState ui, CompositionReference comp,
    LayerReference layer, LibraryPreset style) {
  ui.workspace.usedPreset(style.id);
  app.notifyDocumentChanged();
  ui.model.refresh();
  if (ui.selectedComp != comp) return;
  ui.setSelection([layer]);
  frontCaptionsPanel(ui);
}

Future<void> importCaptionsFrb(BuildContext context, {String? path}) async {
  final app = context.read<LumitState>();
  final ui = context.read<LumitUiState>();
  final comp = ui.selectedComp;
  if (comp == null) return;
  final styles = await textPresets(app, ui);
  if (!context.mounted || ui.selectedComp != comp) return;
  final picked = path ?? await pickCaptionsToOpen();
  if (picked == null) return;
  final file = picked.split(RegExp(r'[\\/]')).last;
  final dot = file.lastIndexOf('.');
  final choice = chosenTextPreset(styles, ui.workspace.captionSettings['style'] as String?);
  try {
    final look = await choice.newCaptionStyle(comp.getSettings().height);
    if (ui.selectedComp != comp) return;
    final layer = comp.importCaptions(
      path: picked,
      name: dot > 0 ? file.substring(0, dot) : file,
      look: look,
      placement: choice.textPlacement,
    );
    _landed(app, ui, comp, layer, choice);
  } catch (error) {
    app.postNotice(l10n.importFailed(picked),
        error: true, cause: error, path: picked);
  }
}

/// The dialogue's body. The answers come back with the audio stream picked,
/// which is the file's and not kept.
class CreateCaptionsBody extends StatefulWidget {
  final String subject;
  final CaptionSettings start;
  final BridgeCaptionLimits Function(String language) usual;
  final LumitUiState ui;
  final List<LibraryPreset> styles;
  final List<BridgeLanguage> languages;
  final List<BridgeSpeechRoute> routes;

  final bool hears;
  final BridgeSpeechReady ready;
  final List<BridgeAudioStream> streams;
  final int? stream;
  final void Function((CaptionSettings, int?)?) onClose;
  final void Function((CaptionSettings, int?)) onBrowse;

  const CreateCaptionsBody({
    super.key,
    required this.subject,
    required this.start,
    required this.usual,
    required this.ui,
    required this.styles,
    required this.languages,
    this.routes = const [],
    required this.hears,
    required this.ready,
    required this.streams,
    this.stream,
    required this.onClose,
    required this.onBrowse,
  });

  @override
  State<CreateCaptionsBody> createState() => _CreateCaptionsBodyState();
}

class _CreateCaptionsBodyState extends State<CreateCaptionsBody> {
  late String _language = widget.start.language;
  late int _speakers = widget.start.speakers;
  late bool _separate = widget.start.separateOverlap;
  late String _style = chosenTextPreset(widget.styles, widget.start.style).id;
  late BridgeCaptionLimits _limits = widget.start.limits;
  late bool _fillers = widget.start.fillers;
  late bool _translate = widget.start.translate && widget.ready.translates;
  bool _withPrompt = false;
  SpeechChoices? _choices;

  @override
  void initState() {
    super.initState();
    if (widget.routes.isNotEmpty) {
      _choices = SpeechChoices(
          widget.routes, _language, widget.ui.workspace.interface.speechModel);
      if (!_translate) _language = _choices!.language;
      _choices!.restore(widget.start.model, widget.start.aligner);
    }
    _updatePrompt();
  }

  void _updatePrompt() {
    _withPrompt = false;
    if (!widget.hears ||
        !widget.ready.pack ||
        (!_translate && _choices != null)) {
      return;
    }
    final id = speechPackFor(
      model: widget.ui.workspace.interface.speechModel,
      language: _language,
      translate: _translate,
    );
    _withPrompt = id != null && id.startsWith('whisper');
  }

  late final TextEditingController _vocabulary = TextEditingController(
    text: widget.start.vocabulary,
  );
  late int? _stream = widget.streams.length > 1
      ? (widget.streams.where((s) => s.place == widget.stream).firstOrNull ??
              widget.streams.first)
          .place
      : null;
  bool _more = false;

  static const double _labels = 132;

  @override
  void dispose() {
    _vocabulary.dispose();
    super.dispose();
  }

  _Answer get _answer => (
        CaptionSettings(
          language: _language,
          speakers: _speakers,
          separateOverlap: _separate,
          style: _style,
          limits: _limits,
          fillers: _fillers,
          vocabulary: _vocabulary.text.trim(),
          translate: _translate,
          model: _choices?.model ?? '',
          aligner: _choices?.aligner,
        ),
        _stream,
      );

  void _create() => widget.onClose(_answer);

  void _pickStyle(LibraryPreset item) {
    final was = chosenTextPreset(widget.styles, _style).captionWords;
    setState(() {
      _style = item.id;
      if (item.captionWords case final words?) {
        _limits = _limits.grouped(words);
      } else if (was != null) {
        final usual = widget.usual(_language);
        _limits = _limits.copyWith(words: usual.words, lines: usual.lines);
      }
    });
  }

  /// A new language brings its own line length and reading speed.
  void _pickLanguage(String language) {
    final usual = widget.usual(language);
    setState(() {
      _language = language;
      _choices?.selectLanguage(language);
      _updatePrompt();
      _limits = _limits.copyWith(
          charsPerLine: usual.charsPerLine, readingSpeed: usual.readingSpeed);
    });
  }

  Widget _number(
    LumitTheme t, {
    required String id,
    required num value,
    required num min,
    required num max,
    required ValueChanged<num> onChanged,
    int decimals = 0,
    String? suffix,
    String? zero,
  }) =>
      Align(
        alignment: AlignmentDirectional.centerStart,
        child: SizedBox(
          width: 84,
          height: dialogControlHeight,
          child: DragValueField(
            key: ValueKey<String>(id),
            value: value,
            min: min,
            max: max,
            decimals: decimals,
            speed: decimals == 2
                ? 0.01
                : decimals > 0
                    ? 0.1
                    : 1,
            suffix: suffix == null ? null : ' $suffix',
            zeroLabel: zero,
            onChanged: onChanged,
          ),
        ),
      );

  Widget _check(String id, bool value, ValueChanged<bool> onChanged) => Align(
        alignment: AlignmentDirectional.centerStart,
        child: HouseCheckbox(
            key: ValueKey<String>(id), value: value, onChanged: onChanged),
      );

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    final w = widget;
    Widget row(String label, Widget control) =>
        dialogRow(t, label, control, labelColumn: _labels);
    const speakers = [0, 1, 2, 3, 4, 5, 6, 7, 8];
    const words = [0, 1, 2, 3, 4, 5, 6, 8, 10];
    final seconds = l10n.unitSymbolSeconds;

    final fold = <Widget>[
      row(
        l10n.captionsWords,
        Align(
            alignment: AlignmentDirectional.centerStart,
            child: dialogDropdown<int>(t,
                id: 'captions-words',
                width: 84,
                value: words.contains(_limits.words) ? _limits.words : 0,
                options: words,
                label: (n) => n == 0 ? l10n.captionsWordsAny : '$n',
                onChanged: (n) =>
                    setState(() => _limits = _limits.copyWith(words: n)))),
      ),
      row(
        l10n.captionsSplitPunctuation,
        captionPunctuation(
            _limits.splitPunctuation,
            (v) => setState(
                () => _limits = _limits.copyWith(splitPunctuation: v))),
      ),
      row(
        l10n.captionsRemovePunctuation,
        CaptionPunctuationRemoval(
            _limits.removePunctuation,
            (v) => setState(
                () => _limits = _limits.copyWith(removePunctuation: v))),
      ),
      row(
        l10n.captionsGap,
        _number(t,
            id: 'captions-gap',
            value: _limits.gapFrames,
            min: 0,
            max: 60,
            suffix: l10n.unitSymbolFramesShort,
            onChanged: (v) => setState(
                () => _limits = _limits.copyWith(gapFrames: v.round()))),
      ),
      row(
        l10n.captionsFillGapsUpTo,
        _number(t,
            id: 'captions-fill-gaps',
            value: _limits.fillGapsUpToMs / 1000,
            min: 0,
            max: 20,
            decimals: 2,
            suffix: seconds,
            zero: l10n.captionsOff,
            onChanged: (v) => setState(() => _limits =
                _limits.copyWith(fillGapsUpToMs: (v * 1000).round()))),
      ),
      row(
        l10n.captionsShortest,
        _number(t,
            id: 'captions-shortest',
            value: _limits.minDurationMs / 1000,
            min: 0.01,
            max: 10,
            decimals: 2,
            suffix: seconds,
            onChanged: (v) => setState(() => _limits = _limits.shortest(v))),
      ),
      row(
        l10n.captionsLongest,
        _number(t,
            id: 'captions-longest',
            value: _limits.maxDurationMs / 1000,
            min: 0.01,
            max: 20,
            decimals: 2,
            suffix: seconds,
            onChanged: (v) => setState(() => _limits = _limits.longest(v))),
      ),
      row(
        l10n.captionsReadingSpeed,
        _number(t,
            id: 'captions-reading-speed',
            value: _limits.readingSpeed,
            min: 0,
            max: 40,
            suffix: l10n.captionsUnitCps,
            zero: l10n.captionsOff,
            onChanged: (v) => setState(
                () => _limits = _limits.copyWith(readingSpeed: v.round()))),
      ),
      row(
        l10n.captionsSpeakerNames,
        Align(
            alignment: AlignmentDirectional.centerStart,
            child: dialogDropdown<BridgeSpeakerLabels>(t,
                id: 'captions-speaker-names',
                width: 140,
                value: _limits.speakerLabels,
                options: BridgeSpeakerLabels.values,
                label: speakerLabelsName,
                onChanged: (v) => setState(
                    () => _limits = _limits.copyWith(speakerLabels: v)))),
      ),
      row(
        l10n.captionsFillers,
        _check(
          'captions-fillers',
          _fillers,
          (v) => setState(() => _fillers = v),
        ),
      ),
      if (w.hears && _withPrompt)
        row(
          l10n.captionsVocabulary,
          HouseTextField(
            key: const ValueKey('captions-vocabulary'),
            controller: _vocabulary,
            width: double.infinity,
          ),
        ),
      if (w.hears && w.ready.translates)
        row(
          l10n.captionsTranslate,
          _check(
            'captions-translate',
            _translate,
            (v) => setState(() {
              _translate = v;
              if (!v && _choices != null) _language = _choices!.language;
              _updatePrompt();
            }),
          ),
        ),
    ];

    return dialogEnter(
      onEnter: _create,
      child: DialogFrame(
        width: 480,
        children: [
          dialogTitleBar(t,
              title: l10n.captionsCreateTitle,
              subject: w.subject,
              onClose: () => w.onClose(null),
              keyPrefix: 'create-captions'),
          Padding(
            padding: dialogBodyPadding,
            child: Column(
              mainAxisSize: MainAxisSize.min,
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                if (w.hears) ...[
                  row(
                    l10n.captionsLanguage,
                    dialogDropdown<String>(t,
                        id: 'captions-language',
                        value: _language,
                        options: [
                          '',
                          for (final l in w.languages)
                            if (_translate ||
                                (_choices?.supports(l.code) ?? true))
                              l.code,
                        ],
                        label: (code) => code.isEmpty
                            ? l10n.captionsDetect
                            : w.languages
                                    .where((l) => l.code == code)
                                    .firstOrNull
                                    ?.name ??
                                code,
                        onChanged: _pickLanguage),
                  ),
                  if (!_translate && _choices != null)
                    ..._choices!.rows(t, row, setState),
                  row(
                    l10n.captionsSpeakers,
                    Align(
                        alignment: AlignmentDirectional.centerStart,
                        child: dialogDropdown<int>(t,
                            id: 'captions-speakers',
                            width: 140,
                            value: speakers.contains(_speakers) ? _speakers : 1,
                            options: speakers,
                            label: (n) => switch (n) {
                                  0 => l10n.captionsDetect,
                                  1 => l10n.captionsSpeakersOne,
                                  _ => '$n',
                                },
                            onChanged: (n) => setState(() => _speakers = n))),
                  ),
                  if (_speakers != 1)
                    row(
                        l10n.speechSeparateOverlap,
                        LumitTooltip(
                            message: l10n.speechSeparateOverlapTip,
                            maxWidth: 280,
                            child: _check('captions-separate', _separate,
                                (v) => setState(() => _separate = v)))),
                  if (w.streams.length > 1)
                    row(
                      l10n.captionsAudioStream,
                      dialogDropdown<int>(t,
                          id: 'captions-stream',
                          value: _stream ?? w.streams.first.place,
                          options: [for (final s in w.streams) s.place],
                          label: (place) => audioStreamLabel(
                              w.streams.firstWhere((s) => s.place == place)),
                          onChanged: (p) => setState(() => _stream = p)),
                    ),
                ],
                Padding(
                  padding: const EdgeInsets.symmetric(vertical: 6),
                  child: Row(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      SizedBox(
                        width: _labels,
                        child: Padding(
                          padding: const EdgeInsets.only(top: 2),
                          child: Text(l10n.captionsStyle, style: t.body),
                        ),
                      ),
                      const SizedBox(width: 10),
                      Expanded(
                        child: TextStylePicker(
                          ui: w.ui,
                          items: w.styles,
                          selected: _style,
                          onPick: _pickStyle,
                          onBrowse: () => w.onBrowse(_answer),
                        ),
                      ),
                    ],
                  ),
                ),
                row(
                  l10n.captionsLines,
                  Align(
                      alignment: AlignmentDirectional.centerStart,
                      child: dialogDropdown<int>(t,
                          id: 'captions-lines',
                          width: 84,
                          value: _limits.lines.clamp(1, 2),
                          options: const [1, 2],
                          label: (n) => '$n',
                          onChanged: (n) => setState(
                              () => _limits = _limits.copyWith(lines: n)))),
                ),
                row(
                  l10n.captionsCharsPerLine,
                  _number(t,
                      id: 'captions-chars',
                      value: _limits.charsPerLine,
                      min: 8,
                      max: 80,
                      onChanged: (v) => setState(() =>
                          _limits = _limits.copyWith(charsPerLine: v.round()))),
                ),
              ],
            ),
          ),
          dialogFold(
            t,
            key: const ValueKey('create-captions-more'),
            title: l10n.captionsMore,
            open: _more,
            onToggle: () => setState(() => _more = !_more),
            readingAt: _labels + 10,
            rows: fold,
          ),
          dialogFooter(
            t,
            keyPrefix: 'create-captions',
            actions: [
              dialogPlainAction(t,
                  key: const ValueKey('create-captions-cancel'),
                  label: l10n.cancel,
                  onPressed: () => w.onClose(null)),
              dialogFilledAction(t,
                  key: const ValueKey('create-captions-go'),
                  label: l10n.captionsCreate,
                  onPressed: _create),
            ],
          ),
        ],
      ),
    );
  }
}

String speakerLabelsName(BridgeSpeakerLabels labels) => switch (labels) {
      BridgeSpeakerLabels.off => l10n.captionsOff,
      BridgeSpeakerLabels.names => l10n.captionsSpeakerNamesNames,
      BridgeSpeakerLabels.dashes => l10n.captionsSpeakerNamesDashes,
    };
