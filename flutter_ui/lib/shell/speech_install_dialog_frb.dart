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

import '../l10n/strings.dart';
import '../state/addons.dart';
import '../theme/theme.dart';
import '../widgets/controls.dart';
import 'dialog_frame.dart';
import 'speech_choices_frb.dart';
import 'settings_rows.dart' show byteSize;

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

/// Offer the runtime and a speech pack, and install what is picked. True once
/// both are in place.
Future<bool> showSpeechInstallDialog(
  BuildContext context, {
  BridgeTranscribeOptions? options,
}) async {
  final service = context.read<LumitUiState>().addons;
  final done = await showLumitModal<bool>(
    context: context,
    builder: (close) =>
        SpeechInstallBody(service: service, onClose: close, options: options),
  );
  return done ?? false;
}

bool hasSpeechPack(AddonService service) =>
    service.packs.any((pack) => pack.task == 'speech' && !pack.broken);

/// The dialogue's body, apart from where it is shown so a test can hand it a
/// service of its own.
class SpeechInstallBody extends StatefulWidget {
  final AddonService service;
  final BridgeTranscribeOptions? options;
  final void Function(bool installed) onClose;
  const SpeechInstallBody({
    super.key,
    this.options,
    required this.service,
    required this.onClose,
  });

  @override
  State<SpeechInstallBody> createState() => _SpeechInstallBodyState();
}

class _SpeechInstallBodyState extends State<SpeechInstallBody> {
  AddonService get _service => widget.service;

  String? _pack;

  bool _installing = false;

  @override
  void initState() {
    super.initState();
    _service.addListener(_heard);
    _service.refresh();
    _refreshChoice();
    if (_service.entries.isEmpty) unawaited(_service.check());
  }

  @override
  void dispose() {
    _service.removeListener(_heard);
    super.dispose();
  }

  void _heard() {
    if (mounted) setState(_refreshChoice);
  }

  bool _packMissing = true;
  List<String>? _matching;
  Object? _entries;
  void _refreshChoice() {
    final o = widget.options;
    if (o == null) {
      _packMissing = !hasSpeechPack(_service);
      return;
    }
    _packMissing = speechPackFor(
          language: o.language,
          model: o.model,
          translate: o.translate,
        ) ==
        null;
    if (!identical(_entries, _service.entries)) {
      _entries = _service.entries;
      _matching = speechCatalogue(
        manifests: [
          for (final entry in _service.entries)
            if (entry.task == 'speech' && entry.manifest != null)
              jsonEncode(entry.manifest),
        ],
        language: o.language,
        model: o.model,
        translate: o.translate,
      );
    }
  }

  bool get _runtimeMissing => !_service.hasRuntime;

  /// The speech packs on offer, the largest first.
  List<Addon> get _packs => [
        for (final entry in _service.entries)
          if (entry.kind == AddonKind.model &&
              entry.task == 'speech' &&
              (_matching?.contains(entry.id) ?? true))
            entry,
      ]..sort((a, b) {
          final ids = _matching;
          return ids == null
              ? b.sizeBytes.compareTo(a.sizeBytes)
              : ids.indexOf(a.id).compareTo(ids.indexOf(b.id));
        });

  Addon? get _picked {
    final packs = _packs;
    for (final pack in packs) {
      if (pack.id == _pack) return pack;
    }
    return packs.firstOrNull;
  }

  String? get _missingAligner {
    final id = widget.options?.aligner;
    if (id == null ||
        id == 'native' ||
        _service.packs.any((p) => p.id == id && !p.broken)) {
      return null;
    }
    return id;
  }

  Addon? get _alignment {
    final id = _missingAligner;
    return id == null
        ? null
        : _service.entries
            .where((e) => e.id == id && e.task == 'alignment')
            .firstOrNull;
  }

  bool get _needsSpeakers =>
      widget.options != null &&
      widget.options!.speakers != 1 &&
      !_service.packs.any((p) => p.task == 'diarization' && !p.broken);
  Addon? get _speakers => _needsSpeakers
      ? _service.entries
          .where((e) => e.task == 'diarization' && e.manifest != null)
          .firstOrNull
      : null;

  List<Addon> get _wanted => [
        if (_runtimeMissing)
          if (_service.runtimeOffered case final runtime?) runtime,
        if (_packMissing)
          if (_picked case final pack?) pack,
        if (_alignment case final alignment?) alignment,
        if (_speakers case final speakers?) speakers,
      ];

  bool get _ready =>
      !_runtimeMissing &&
      !_packMissing &&
      _missingAligner == null &&
      !_needsSpeakers;

  Future<void> _install() async {
    setState(() => _installing = true);
    for (final addon in _wanted) {
      await _service.install(addon.id);
      if (!mounted) return;
      if (_service.stage != AddonStage.done) {
        setState(() => _installing = false);
        return;
      }
    }
    if (!mounted) return;
    setState(() => _installing = false);
    if (_ready) widget.onClose(true);
  }

  void _cancel() {
    if (_service.busy) _service.cancel();
    widget.onClose(false);
  }

  String _failure(AddonFailure why) => switch (why) {
        AddonFailure.network => l10n.settingsAddonsFailedNetwork,
        AddonFailure.catalogue => l10n.settingsAddonsFailedCatalogue,
        AddonFailure.manifest => l10n.settingsAddonsFailedManifest,
        AddonFailure.unsupported => l10n.settingsAddonsFailedUnsupported,
        AddonFailure.incomplete => l10n.settingsAddonsFailedIncomplete,
        AddonFailure.checksum => l10n.settingsAddonsFailedChecksum,
        AddonFailure.busy => l10n.settingsAddonsFailedBusy,
        AddonFailure.refused => l10n.settingsAddonsFailedRefused,
        AddonFailure.removeRefused => l10n.settingsAddonsFailedRemove,
      };

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    final checking = _service.stage == AddonStage.checking;
    final runtime = _service.runtimeOffered;
    final packs = _packs;
    final picked = _picked;
    final wanted = _wanted;
    final whole = wanted.fold<int>(0, (sum, a) => sum + a.sizeBytes);
    final failure = _service.failure;
    final busy = _installing || _service.busy;
    final working = _service.working;
    Addon? coming;
    for (final addon in wanted) {
      if (addon.id == working) coming = addon;
    }

    Widget size(int bytes) => Text(byteSize(bytes), style: dialogMono(t));
    final none = !checking &&
        ((_packMissing && packs.isEmpty) ||
            (_missingAligner != null && _alignment == null) ||
            (_needsSpeakers && _speakers == null) ||
            (_runtimeMissing && runtime == null));

    final rows = <Widget>[
      if (_runtimeMissing && runtime != null)
        dialogRow(
          t,
          runtime.name.isNotEmpty ? runtime.name : l10n.settingsAddonsRuntime,
          Align(
            alignment: AlignmentDirectional.centerEnd,
            child: size(runtime.sizeBytes),
          ),
          labelColumn: 220,
          key: const ValueKey('speech-install-runtime'),
        ),
      if (_packMissing)
        for (final pack in packs)
          _packRow(t, pack, selected: pack.id == picked?.id, enabled: !busy),
      for (final alignment in [_alignment, _speakers].whereType<Addon>())
        dialogRow(
            t,
            alignment.name,
            Align(
                alignment: AlignmentDirectional.centerEnd,
                child: size(alignment.sizeBytes)),
            labelColumn: 220),
      if (none)
        Padding(
          padding: const EdgeInsets.symmetric(vertical: 6),
          child: Text(l10n.speechInstallNoneOffered,
              key: const ValueKey('speech-install-none'), style: t.body),
        ),
      if (checking)
        Padding(
          padding: const EdgeInsets.symmetric(vertical: 6),
          child: Text(l10n.speechInstallChecking, style: t.small),
        ),
      if (coming != null) ...[
        const SizedBox(height: 10),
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
    ];

    return dialogEnter(
      onEnter: () {
        if (!busy && wanted.isNotEmpty) unawaited(_install());
      },
      child: DialogFrame(
        width: 420,
        children: [
          dialogTitleBar(t,
              title: l10n.speechInstallTitle,
              onClose: _cancel,
              keyPrefix: 'speech-install'),
          Padding(
            padding: dialogBodyPadding,
            child: Column(
              mainAxisSize: MainAxisSize.min,
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: rows,
            ),
          ),
          dialogFooter(
            t,
            keyPrefix: 'speech-install',
            summary: failure != null
                ? _failure(failure)
                : whole > 0
                    ? byteSize(whole)
                    : '',
            actions: [
              dialogPlainAction(t,
                  key: const ValueKey('speech-install-cancel'),
                  label: none ? l10n.close : l10n.cancel,
                  onPressed: _cancel),
              if (!none)
                dialogFilledAction(t,
                    key: const ValueKey('speech-install-go'),
                    label: l10n.settingsAddonsInstall,
                    onPressed: busy ||
                            wanted.isEmpty ||
                            (_packMissing && picked == null)
                        ? null
                        : () => unawaited(_install())),
            ],
          ),
        ],
      ),
    );
  }

  Widget _packRow(LumitTheme t, Addon pack,
          {required bool selected, required bool enabled}) =>
      HoverMark(
        key: ValueKey<String>('speech-install-pack-${pack.id}'),
        cursor: enabled ? SystemMouseCursors.click : MouseCursor.defer,
        builder: (context, lit) => GestureDetector(
          behavior: HitTestBehavior.opaque,
          onTap: enabled ? () => setState(() => _pack = pack.id) : null,
          child: Padding(
            padding: const EdgeInsets.symmetric(vertical: 4),
            child: Row(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                HouseRadio(
                  selected: selected,
                  enabled: enabled,
                  onChanged: () => setState(() => _pack = pack.id),
                ),
                const SizedBox(width: 8),
                Expanded(
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Text(pack.name.isEmpty ? pack.id : pack.name,
                          style: t.body.copyWith(
                              color: Color.lerp(
                                  t.body.color, t.textPrimary, lit))),
                      if (pack.notes.isNotEmpty)
                        Text(pack.notes, style: t.small),
                    ],
                  ),
                ),
                const SizedBox(width: 8),
                Text(byteSize(pack.sizeBytes), style: dialogMono(t)),
              ],
            ),
          ),
        ),
      );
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
