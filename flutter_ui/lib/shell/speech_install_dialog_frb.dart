// Hearing speech: starting a transcription, the small dialogue that installs
// the speech model when it is missing, and the words every progress readout
// shares.

import 'dart:async';
import 'dart:convert';

import '../panels/audio_streams_menu_frb.dart' show audioStreamLabel;

import 'package:lumit_flutter/src/rust/api/streams.dart';

import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/src/rust/api/footage.dart';
import 'package:lumit_flutter/src/rust/api/transcript.dart';
import 'package:provider/provider.dart';

import '../icons/icons.dart';
import '../l10n/strings.dart';
import '../state/addons.dart';
import '../theme/theme.dart';
import '../widgets/controls.dart';
import 'dialog_frame.dart';
import 'speech_choices_frb.dart';
import 'settings_rows.dart' show addonFailureText, byteSize;

/// Hear [items], asking to install the speech model first when it is missing.
/// What [TranscriptionState.start] returns: null when nothing ran.
Future<BridgeTranscribeOutcome?> transcribeWithPrompt(
  BuildContext context,
  List<FootageReference> items,
  BridgeTranscribeOptions options, {
  bool configured = false,
}) async {
  final app = context.read<LumitState>();
  final ui = context.read<LumitUiState>();
  if (items.isEmpty || app.transcription.running) return null;
  final choices = SpeechChoices(
      speechRoutes(), options.language, ui.workspace.interface.speechModel);
  var language = options.translate ? options.language : choices.language;
  var speakers = options.speakers;
  var separate = options.separateOverlap ?? true;
  var stream = options.stream;
  var selection = options.start != null || options.end != null;
  if (!configured) {
    final languages = transcriptionLanguages()
        .where((l) => options.translate || choices.supports(l.code))
        .toList();
    final streams = items.length == 1
        ? items.single.audioStreams()
        : const <BridgeAudioStream>[];
    if (streams.length > 1 && !streams.any((e) => e.place == stream)) {
      stream = streams.first.place;
    }
    final t = ThemeScope.of(context).theme;
    final accepted = await showLumitModal<bool>(
      context: context,
      id: 'transcribe',
      builder: (close) => StatefulBuilder(
        builder: (context, update) {
          Widget row(String label, Widget control) =>
              dialogRow(t, label, control, labelColumn: 128);
          return dialogEnter(
            onEnter: () => close(true),
            child: DialogFrame(
              width: 466,
              children: [
                dialogTitleBar(
                  t,
                  title: l10n.transcriptTranscribe,
                  onClose: () => close(false),
                  keyPrefix: 'transcribe',
                ),
                Padding(
                  padding: dialogBodyPadding,
                  child: Column(
                    mainAxisSize: MainAxisSize.min,
                    children: [
                      row(
                        l10n.captionsLanguage,
                        dialogDropdown<String>(
                          t,
                          id: 'transcript-language',
                          value: language,
                          options: ['', for (final l in languages) l.code],
                          label: (code) => code.isEmpty
                              ? l10n.captionsDetect
                              : languages
                                      .where((l) => l.code == code)
                                      .firstOrNull
                                      ?.name ??
                                  code,
                          onChanged: (v) => update(() {
                            language = v;
                            choices.selectLanguage(v);
                          }),
                        ),
                      ),
                      if (!options.translate) ...choices.rows(t, row, update),
                      if (streams.length > 1)
                        row(
                          l10n.captionsAudioStream,
                          dialogDropdown<int>(
                            t,
                            id: 'transcript-stream',
                            value: stream!,
                            options: [for (final s in streams) s.place],
                            label: (p) => audioStreamLabel(
                              streams.firstWhere((s) => s.place == p),
                            ),
                            onChanged: (v) => update(() => stream = v),
                          ),
                        ),
                      row(
                        l10n.captionsSpeakers,
                        dialogDropdown<int>(
                          t,
                          id: 'transcript-speaker-count',
                          value: speakers,
                          options:
                              {0, 1, 2, 3, 4, 5, 6, 7, 8, speakers}.toList(),
                          label: (n) => switch (n) {
                            0 => l10n.captionsDetect,
                            1 => l10n.transcriptSpeakersOne,
                            _ => n.toString(),
                          },
                          onChanged: (v) => update(() => speakers = v),
                        ),
                      ),
                      if (speakers != 1)
                        row(
                            l10n.speechSeparateOverlap,
                            Align(
                                alignment: AlignmentDirectional.centerStart,
                                child: LumitTooltip(
                                    message: l10n.speechSeparateOverlapTip,
                                    maxWidth: 280,
                                    child: HouseCheckbox(
                                        value: separate,
                                        onChanged: (v) =>
                                            update(() => separate = v))))),
                      if (options.start != null || options.end != null)
                        row(
                          l10n.speechSourceRange,
                          dialogDropdown<bool>(
                            t,
                            id: 'transcript-range',
                            value: selection,
                            options: const [true, false],
                            label: (v) => v
                                ? l10n.transcriptRangeSelection
                                : l10n.speechFullRecording,
                            onChanged: (v) => update(() => selection = v),
                          ),
                        ),
                    ],
                  ),
                ),
                dialogFooter(
                  t,
                  keyPrefix: 'transcribe',
                  actions: [
                    dialogPlainAction(
                      t,
                      key: const ValueKey('transcribe-cancel'),
                      label: l10n.cancel,
                      onPressed: () => close(false),
                    ),
                    dialogFilledAction(
                      t,
                      key: const ValueKey('transcribe-go'),
                      label: l10n.transcriptTranscribe,
                      onPressed: () => close(true),
                    ),
                  ],
                ),
              ],
            ),
          );
        },
      ),
    );
    if (accepted != true || !context.mounted) return null;
  }
  final choice = BridgeTranscribeOptions(
    model: options.translate
        ? ''
        : configured && options.model.isNotEmpty
            ? options.model
            : choices.model,
    aligner: options.translate
        ? 'native'
        : configured
            ? options.aligner ?? choices.aligner
            : choices.aligner,
    language: language,
    speakers: speakers,
    separateOverlap: separate,
    stream: stream,
    translate: options.translate,
    speakerName: options.speakerName,
    vocabulary: options.vocabulary,
    restart: !selection && (options.restart || options.end != null),
    start: selection ? options.start : null,
    end: selection ? options.end : null,
  );
  return app.transcription.start(
    items,
    choice,
    install: () => showSpeechInstallDialog(context, options: choice),
  );
}

/// Offer the speech models, and install what is ticked. [options] as the models
/// now installed can carry them out, or null when they can't.
Future<BridgeTranscribeOptions?> showSpeechInstallDialog(
  BuildContext context, {
  required BridgeTranscribeOptions options,
}) async {
  final service = context.read<LumitUiState>().addons;
  final done = await showLumitModal<bool>(
    context: context,
    id: 'speech-install',
    builder: (close) =>
        SpeechInstallBody(service: service, onClose: close, options: options),
  );
  return done == true ? _withInstalled(options) : null;
}

/// A model asked for and left unticked gives way to one that is installed.
BridgeTranscribeOptions? _withInstalled(BridgeTranscribeOptions options) {
  bool has(String model, [String? aligner]) =>
      speechPackFor(
          language: options.language,
          model: model,
          translate: options.translate,
          aligner: aligner) !=
      null;
  final route = speechRoutes()
      .where((route) => route.language == options.language)
      .firstOrNull;
  final match = [
    for (final model in {options.model, '', ...?route?.models})
      for (final timing in {options.aligner ?? '', '', ...?route?.aligners})
        (model, timing)
  ].where((pair) => has(pair.$1, pair.$2)).firstOrNull;
  if (match == null) return null;
  final (model, timing) = match;
  final aligner = timing.isEmpty ? null : timing;
  return BridgeTranscribeOptions(
    model: model,
    aligner: aligner,
    language: options.language,
    speakers: speechReady().speakers ? options.speakers : 1,
    separateOverlap: options.separateOverlap,
    stream: options.stream,
    translate: options.translate,
    speakerName: options.speakerName,
    vocabulary: options.vocabulary,
    restart: options.restart,
    start: options.start,
    end: options.end,
  );
}

/// The dialogue's body, apart from where it is shown so a test can hand it a
/// service of its own.
class SpeechInstallBody extends StatefulWidget {
  final AddonService service;
  final BridgeTranscribeOptions options;
  final void Function(bool installed) onClose;
  const SpeechInstallBody({
    super.key,
    required this.options,
    required this.service,
    required this.onClose,
  });

  @override
  State<SpeechInstallBody> createState() => _SpeechInstallBodyState();
}

class _SpeechInstallBodyState extends State<SpeechInstallBody> {
  AddonService get _service => widget.service;

  final _names = {for (final l in transcriptionLanguages()) l.code: l.name};
  List<BridgeSpeechModel> _models = const [];
  List<String> _timing = const [];
  Object? _entries;

  /// The models to fetch. Filled with the set this transcription does best
  /// with, until somebody ticks a list of their own.
  final Set<String> _ticked = {};
  final Set<String> _open = {};
  bool _chosen = false;
  bool _heard = false;
  int _roomCheck = 0;
  bool? _room;
  bool _installing = false;

  @override
  void initState() {
    super.initState();
    _service.addListener(_changed);
    _service.refresh();
    _read();
    if (_service.entries.isEmpty) unawaited(_service.check());
  }

  @override
  void dispose() {
    _service.removeListener(_changed);
    _stop();
    super.dispose();
  }

  void _changed() {
    if (mounted) setState(_read);
  }

  /// What the catalogue offers and what is installed, read when either changes.
  void _read() {
    final now = (_service.entries, _service.installed);
    if (_entries == now) return;
    _entries = now;
    final routes = speechRoutes();
    _timing = routes
            .where((r) => r.language == widget.options.language)
            .firstOrNull
            ?.aligners ??
        const [];
    final order = {
      for (final route in routes) ...[...route.models, ...route.aligners],
    }.toList();
    int place(BridgeSpeechModel model) {
      final at = order.indexOf(model.id);
      return at < 0 ? order.length : at;
    }

    _models = speechModels(manifests: _manifests(null))
      ..sort((a, b) => place(a).compareTo(place(b)));
    _ticked.removeWhere((id) => !_models.any((m) => m.id == id && !m.installed));
    if (!_chosen) _tickBest();
    _weigh();
  }

  List<String> _manifests(Set<String>? only) => [
        for (final entry in _service.entries)
          if (entry.manifest case final manifest?
              when only == null || only.contains(entry.id))
            jsonEncode(manifest),
      ];

  List<String> _fits(String model, [Set<String>? only]) => speechCatalogue(
      manifests: _manifests(only),
      language: widget.options.language,
      model: model,
      translate: widget.options.translate);

  bool _installed(String model) =>
      speechPackFor(
          language: widget.options.language,
          model: model,
          translate: widget.options.translate) !=
      null;

  Iterable<BridgeSpeechModel> _of(BridgeSpeechGroup group) =>
      _models.where((model) => model.group == group);

  bool _has(String id) =>
      _ticked.contains(id) || _models.any((m) => m.id == id && m.installed);

  void _tickBest() {
    final o = widget.options;
    _ticked.clear();
    if (!_installed(o.model)) {
      if (_fits(o.model).firstOrNull case final best?) _ticked.add(best);
    }
    final timing = _of(BridgeSpeechGroup.wordTiming);
    if (o.aligner case final id?
        when timing.any((m) => m.id == id && !m.installed)) {
      _ticked.add(id);
    }
    _tickNeeded();
    final speakers = _of(BridgeSpeechGroup.speakers);
    if (o.speakers != 1 && !speakers.any((m) => m.installed)) {
      if (speakers.firstOrNull case final model?) _ticked.add(model.id);
    }
  }

  /// A model that leaves the timing to another brings one with it.
  void _tickNeeded() {
    for (final model in _models) {
      if (model.needs.isEmpty ||
          !_ticked.contains(model.id) &&
              !(model.installed && widget.options.model == model.id)) {
        continue;
      }
      final needs = model.languages.contains(widget.options.language)
          ? _timing.where(model.needs.contains)
          : model.needs;
      if (needs.any(_has)) continue;
      final offered =
          needs.where((id) => _models.any((m) => m.id == id)).firstOrNull;
      if (offered != null) _ticked.add(offered);
    }
  }

  /// Whether what is ticked or installed hears the language asked for, and
  /// whether the disk has room for it.
  void _weigh() {
    final fits = _fits('', _ticked);
    _heard = _of(BridgeSpeechGroup.recognition).any((m) =>
        (fits.contains(m.id) || m.installed && _installed(m.id)) &&
        (m.needs.isEmpty || _timing.any(_has)));
    if (!_heard) {
      _heard = speechPackFor(
              language: widget.options.language,
              model: '',
              aligner: '',
              translate: widget.options.translate) !=
          null;
    }
    _room = null;
    unawaited(_checkRoom(++_roomCheck));
  }

  Future<void> _checkRoom(int check) async {
    final room = await _service.hasRoom(_bytes);
    if (mounted && check == _roomCheck) setState(() => _room = room);
  }

  void _tick(BridgeSpeechModel model, bool on) => setState(() {
        _chosen = true;
        if (on) {
          _ticked.add(model.id);
          _tickNeeded();
        } else {
          _ticked.remove(model.id);
          _ticked.removeWhere((id) => _models.any((m) =>
              m.id == id && m.needs.isNotEmpty && !m.needs.any(_has)));
        }
        _weigh();
      });

  bool get _runtimeMissing => !_service.hasRuntime;

  /// The runtime first, as every model is run by it.
  List<Addon> get _wanted => [
        if (_runtimeMissing && (_ticked.isNotEmpty || _heard))
          if (_service.runtimeOffered case final runtime?) runtime,
        for (final entry in _service.entries)
          if (_ticked.contains(entry.id)) entry,
      ];

  int get _bytes => _wanted.fold(0, (sum, addon) => sum + addon.sizeBytes);

  Future<void> _install() async {
    setState(() {
      _installing = true;
      _chosen = true;
    });
    for (final addon in _wanted) {
      await _service.install(addon.id);
      if (!mounted || !_installing) return;
      if (_service.stage != AddonStage.done) {
        setState(() => _installing = false);
        return;
      }
    }
    setState(() => _installing = false);
    widget.onClose(true);
  }

  void _stop() {
    if (!_installing) return;
    _installing = false;
    _service.cancel();
  }

  void _cancel() {
    _stop();
    widget.onClose(false);
  }

  /// Why what is ticked can't hear the recording.
  String get _unheard {
    if (widget.options.translate) return l10n.speechInstallNoEnglish;
    final name = _names[widget.options.language];
    return name == null
        ? l10n.speechInstallNoDetect
        : l10n.speechInstallNotHeard(name);
  }

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    final checking = _service.stage == AddonStage.checking;
    final wanted = _wanted;
    final failure = _service.failure;
    final busy = _installing || _service.busy;
    final coming =
        wanted.where((addon) => addon.id == _service.working).firstOrNull;
    final none = !checking &&
        (!_heard && _of(BridgeSpeechGroup.recognition).isEmpty ||
            (_runtimeMissing && _service.runtimeOffered == null));
    final ready =
        !none && !busy && _heard && _room == true && wanted.isNotEmpty;

    Widget group(String title, BridgeSpeechGroup of) => dialogSection(
        t, title, [for (final model in _of(of)) _row(t, model, busy: busy)]);

    return dialogEnter(
      onEnter: () {
        if (ready) unawaited(_install());
      },
      child: DialogFrame(
        width: 460,
        children: [
          dialogTitleBar(t,
              title: l10n.speechInstallTitle,
              onClose: _cancel,
              keyPrefix: 'speech-install'),
          if (none || checking && _models.isEmpty)
            Padding(
              padding: dialogBodyPadding,
              child: checking
                  ? Text(l10n.speechInstallChecking, style: t.small)
                  : Text(l10n.speechInstallNoneOffered,
                      key: const ValueKey('speech-install-none'),
                      style: t.body),
            )
          else ...[
            group(l10n.addonTaskSpeech, BridgeSpeechGroup.recognition),
            if (_of(BridgeSpeechGroup.wordTiming).isNotEmpty)
              group(l10n.speechWordTiming, BridgeSpeechGroup.wordTiming),
            if (_of(BridgeSpeechGroup.speakers).isNotEmpty)
              group(l10n.captionsSpeakers, BridgeSpeechGroup.speakers),
          ],
          Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              if (coming != null) _progress(t, coming),
              dialogFooter(
                t,
                keyPrefix: 'speech-install',
                summary: failure != null
                    ? addonFailureText(failure)
                    : none || checking
                        ? ''
                        : !_heard
                            ? _unheard
                            : _room == false && !busy
                                ? addonFailureText(AddonFailure.room)
                                : byteSize(_bytes),
                actions: [
                  dialogPlainAction(t,
                      key: const ValueKey('speech-install-cancel'),
                      label: none ? l10n.close : l10n.cancel,
                      onPressed: _cancel),
                  if (!none)
                    dialogFilledAction(t,
                        key: const ValueKey('speech-install-go'),
                        label: l10n.settingsAddonsInstall,
                        onPressed: ready ? () => unawaited(_install()) : null),
                ],
              ),
            ],
          ),
        ],
      ),
    );
  }

  Widget _progress(LumitTheme t, Addon coming) => Padding(
        padding: const EdgeInsets.fromLTRB(
            dialogPadding, 0, dialogPadding, dialogPadding),
        child: Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            Row(
              children: [
                Expanded(
                  child: Text(
                    coming.name.isEmpty ? coming.id : coming.name,
                    overflow: TextOverflow.ellipsis,
                    style: t.small,
                  ),
                ),
                const SizedBox(width: 8),
                _service.stage == AddonStage.downloading
                    ? Text('${(_service.fraction * 100).floor()}%',
                        style: dialogMono(t))
                    : const DoneMark(done: false),
              ],
            ),
            const SizedBox(height: 4),
            HouseProgressBar(
                key: const ValueKey('speech-install-progress'),
                fraction: _service.fraction),
          ],
        ),
      );

  static const double _twirl = 18;
  static const double _tickWidth = 20;

  Widget _row(LumitTheme t, BridgeSpeechModel model, {required bool busy}) {
    final open = _open.contains(model.id);
    final languages = model.languages;
    void turn() => setState(
        () => open ? _open.remove(model.id) : _open.add(model.id));
    return Column(
      key: ValueKey<String>('speech-install-model-${model.id}'),
      mainAxisSize: MainAxisSize.min,
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        SizedBox(
          height: dialogControlHeight,
          child: Row(
            children: [
              SizedBox(
                width: _twirl,
                child: languages.isEmpty
                    ? null
                    : HouseButton(
                        key: ValueKey<String>(
                            'speech-install-languages-${model.id}'),
                        small: true,
                        frameless: true,
                        padding: EdgeInsets.zero,
                        onPressed: turn,
                        child: Semantics(
                          label: l10n.speechInstallLanguagesOf(model.name),
                          expanded: open,
                          child: TwirlTurn(
                            open: open,
                            child: lumitIcon(
                                open
                                    ? LumitIcon.twirlOpen
                                    : LumitIcon.twirlClosed,
                                size: iconSize,
                                color: t.textMuted),
                          ),
                        ),
                      ),
              ),
              Expanded(
                child: Align(
                  alignment: AlignmentDirectional.centerStart,
                  child: MergeSemantics(
                    child: Semantics(
                      checked: model.installed || _ticked.contains(model.id),
                      enabled: !busy && !model.installed,
                      child: HouseCheckbox(
                        key: ValueKey<String>('speech-install-tick-${model.id}'),
                        value: model.installed || _ticked.contains(model.id),
                        label: model.name.isEmpty ? model.id : model.name,
                        onChanged: busy || model.installed
                            ? null
                            : (on) => _tick(model, on),
                      ),
                    ),
                  ),
                ),
              ),
              if (languages.isNotEmpty)
                GestureDetector(
                  behavior: HitTestBehavior.opaque,
                  onTap: turn,
                  child: Text(l10n.speechInstallLanguages(languages.length),
                      style: t.small),
                ),
              SizedBox(
                width: 72,
                child: Text(
                  model.installed
                      ? l10n.speechInstallInstalled
                      : byteSize(model.size),
                  textAlign: TextAlign.end,
                  style: model.installed ? t.small : dialogMono(t),
                ),
              ),
            ],
          ),
        ),
        if (open)
          Padding(
            padding: const EdgeInsetsDirectional.only(
                start: _twirl + _tickWidth, bottom: 6),
            child: LayoutBuilder(
              builder: (context, box) => Wrap(
                children: [
                  for (final code in languages)
                    SizedBox(
                      width: (box.maxWidth / 3).floorToDouble(),
                      child: Padding(
                        padding: const EdgeInsetsDirectional.only(
                            end: 8, bottom: 3),
                        child: Text(_names[code] ?? code,
                            overflow: TextOverflow.ellipsis, style: t.small),
                      ),
                    ),
                ],
              ),
            ),
          ),
      ],
    );
  }
}

String transcriptionStep(BridgeTranscribeEvent event, String file,
    BridgeSpeechActivity? model, bool cancelling,
    {bool showModel = true}) {
  if (cancelling) return l10n.speechStopping;
  if (event.stage == BridgeTranscribeStage.separating) {
    return [l10n.speechSeparating, if (file.isNotEmpty) file].join(" · ");
  }
  if (event.stage == BridgeTranscribeStage.speakers) {
    return file.isEmpty
        ? l10n.transcriptStageSpeakers
        : l10n.transcribeSpeakers(file);
  }
  if (event.stage == BridgeTranscribeStage.failed) return l10n.transcriptFailed;
  if (event.stage == BridgeTranscribeStage.done) return l10n.done;
  final stage = switch (model) {
    BridgeSpeechActivity(loading: true) => l10n.speechLoadingModel,
    _ when event.stage == BridgeTranscribeStage.correcting =>
      l10n.speechCorrecting,
    null => l10n.speechPreparing,
    BridgeSpeechActivity(alignment: true) => l10n.speechAligning,
    BridgeSpeechActivity(detecting: true) => l10n.speechDetecting,
    _ => l10n.speechWriting,
  };
  return [
    stage,
    if (file.isNotEmpty) file,
    if (showModel && model != null) model.name
  ].join(' · ');
}

String? transcriptionTimeLeft(BridgeTranscribeEvent event) {
  final seconds = event.remaining;
  if (seconds <= 0 || event.fraction <= 0) return null;
  final minutes = (seconds / 60).round();
  if (minutes < 1) return l10n.exportLeftUnderMinute;
  return minutes < 120
      ? l10n.exportLeftMinutes('$minutes')
      : l10n.exportLeftHours('${(minutes / 60).round()}');
}

/// How many times faster than it plays the sound is being heard, once known.
String? transcriptionSpeed(BridgeTranscribeEvent event) => event.speed > 0
    ? l10n.transcribeSpeed(event.speed.toStringAsFixed(1))
    : null;
