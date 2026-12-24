// The Audio panel (docs/09, the approved AudioWorkspace board), down a column.
//
// **The output's levels**, the stereo bars off the engine's tap with their scale
// under them. **The picked layer's sound**: Volume and Pan with their stopwatches,
// the fade wells with their curve buttons, and the two graph-template buttons,
// whose staged chains are ordinary graph wires the Graph panel draws and the user
// can retune or delete. **Beats**, the face of the beat engine (docs/09 §5): one
// press to generate at rest, and its source, sensitivity, range, spacing and tempo
// a twirl away.
//
// The bars animate at UI rate inside their own RepaintBoundary off the shared
// meter feed; everything else rebuilds only when the document or the
// selection moves (the rebuild gates).

import 'dart:async';
import 'dart:math' show min;

import 'package:flutter/foundation.dart' show ValueListenable;
import 'package:flutter/services.dart' show Clipboard, ClipboardData;
import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/src/rust/api/beats.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/graph.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:provider/provider.dart';
import 'package:uuid/uuid.dart';

import '../icons/icons.dart';
import '../icons/lumit_icon.dart' as glyph;
import '../icons/lumit_icons.dart';
import '../l10n/engine_labels.dart';
import '../l10n/strings.dart';
import '../state/app_state.dart';
import '../state/beats_notice.dart';
import '../state/comp_time.dart';
import '../state/source_asks.dart';
import '../state/template_controls.dart' show ControlRow;
import '../state/ui_state.dart';
import '../theme/motion.dart';
import '../theme/theme.dart';
import '../widgets/controls.dart';
import 'audio_loudness.dart';
import 'audio_meters_feed.dart';
import 'audio_routes_frb.dart';
import 'clip_fade_popover.dart' show FadeCurveGlyph;
import 'control_rows.dart' show volumeControlRow;
import 'drive_chain.dart' show stageAudioChain;
import 'effect_param_row_frb.dart' show contentExpressionField;
import 'graph_maths.dart' show rationalSeconds;
import 'keyframe_controls_frb.dart';
import 'param_row_menu.dart';
import 'layer_fold_frb.dart' show asOneUndoStep;
import 'lower_behind.dart';
import 'mixer_meter.dart' show PanPot;
import 'mixer_panel_frb.dart' show meterRows, panLabel;
import 'placeholder.dart';
import 'timeline_extras_frb.dart' show showMenuAt;
import 'timeline_outline_row_frb.dart' show RowRenameField;

/// The fade commands' silence, the engine's own floor
/// (`lumit_audio::mix::VOLUME_FLOOR_DB`).
const double _fadeFloorDb = -100;

typedef AudioFade = ({
  int first,
  double seconds,
  BridgeFadeShape shape,
  double level,
});

/// The fade at the layer's in point ([rising]) or out point, read off its
/// Volume keys, or null when that end has none.
///
/// A fade is two neighbouring keys, silence on the edge and the level on the
/// inside, which is all the fade commands write. The shape is read back from
/// the two sides they set: straight at both ends is Linear, eased only at the
/// loud end is Exponential, and anything else Ease. [slack] is how far from
/// the edge the silent key may sit, since the edge is read in whole frames.
AudioFade? audioFadeOf(
  BridgeScalar volume, {
  required double edgeSeconds,
  required bool rising,
  required double slack,
}) {
  if (volume is! BridgeScalar_Keyframed) return null;
  final keys = volume.field0;
  for (var i = 0; i + 1 < keys.length; i++) {
    final quiet = rising ? keys[i] : keys[i + 1];
    final loud = rising ? keys[i + 1] : keys[i];
    if ((rationalSeconds(quiet.time) - edgeSeconds).abs() > slack) continue;
    if (quiet.value > _fadeFloorDb + 0.1 || loud.value <= quiet.value) {
      continue;
    }
    final quietStraight = (rising ? quiet.interpOut : quiet.interpIn)
        is BridgeSideInterp_Linear;
    final loudStraight =
        (rising ? loud.interpIn : loud.interpOut) is BridgeSideInterp_Linear;
    return (
      first: i,
      seconds:
          (rationalSeconds(keys[i + 1].time) - rationalSeconds(keys[i].time))
              .abs(),
      shape: quietStraight
          ? (loudStraight ? BridgeFadeShape.linear : BridgeFadeShape.exponential)
          : BridgeFadeShape.ease,
      level: loud.value,
    );
  }
  return null;
}

const double audioLabelWidth = 74;
const double audioValueWidth = 72;

enum BeatRange { wholeComp, workArea }

class AudioPanelFrb extends StatefulWidget {
  /// A test's own feed, silent and hand-pulsed; the application passes none.
  final AudioMeterFeed? feed;

  const AudioPanelFrb({super.key, this.feed});

  @override
  State<AudioPanelFrb> createState() => _AudioPanelFrbState();
}

class _AudioPanelFrbState extends State<AudioPanelFrb> {
  late final AudioMeterFeed _feed = widget.feed ?? AudioMeterFeed();

  // --- The Beats section's own settings, panel state until Generate runs.
  /// Empty string is the comp's own mix, else a layer id — the same two
  /// shapes the engine's Source takes.
  String _source = '';
  double _sensitivity = 50;
  BeatRange _range = BeatRange.wholeComp;
  int _minSpacingMs = 120;

  double _tappedBpm = 0;
  CompositionReference? _tappedComp;
  Timer? _tapWrite;

  double _phaseMs = 0;
  int _beatsPerBar = 4;

  /// Tap tempo: the last few tap moments; the median gap is the tempo.
  final List<DateTime> _taps = [];

  /// Beats twirled open. Shut to begin with: generating is one press, and what
  /// tunes it is wanted far less often.
  bool _beatsOpen = false;

  /// Whether the comp holds generated beat markers, so Clear only shows when it
  /// has something to clear. Asked once per document revision.
  bool _hasBeats = false;
  (UuidValue, int?)? _beatsAskedAt;

  TextEditingController? _rename;

  void _endRename(BridgeLayerEntry entry, {required bool commit}) {
    final text = _rename?.text.trim();
    setState(() {
      _rename?.dispose();
      _rename = null;
    });
    if (commit && text != null && text.isNotEmpty && text != entry.info.name) {
      entry.layer.rename(name: text);
      Provider.of<LumitUiState>(context, listen: false).model.refresh();
    }
  }

  final Map<String, bool> _hasAudio = {};
  final SourceAsks _asks = SourceAsks();

  /// Whether the panel has been on screen a frame. The selected layer's rows
  /// come up into place when the pick changes, and are simply there when the
  /// panel itself arrives.
  bool _settled = false;

  @override
  void initState() {
    super.initState();
    if (widget.feed == null) {
      final ui = Provider.of<LumitUiState>(context, listen: false);
      meterPeakHoldSeconds = ui.workspace.interface.peakHoldSeconds;
      _feed.start(
          wake: Listenable.merge([ui.playing, ui.playheadFrame]),
          playing: ui.playing,
          follow: false);
    }
    WidgetsBinding.instance.addPostFrameCallback((_) => _settled = true);
  }

  @override
  void dispose() {
    if (widget.feed == null) _feed.dispose();
    _tapWrite?.cancel();
    _rename?.dispose();
    super.dispose();
  }

  void _refreshAudio(List<BridgeLayerEntry> layers) {
    for (final entry in layers) {
      final id = entry.layer.internallayerId.toString();
      if (!_asks.due(context, entry, settled: _hasAudio[id] ?? false)) continue;
      _hasAudio.putIfAbsent(id, () => false);
      entry.layer.hasAudio().then((has) {
        if (!mounted || _hasAudio[id] == has) return;
        setState(() => _hasAudio[id] = has);
      });
    }
  }

  @override
  Widget build(BuildContext context) {
    final ui = Provider.of<LumitUiState>(context);
    final comp = ui.selectedComp;
    if (comp == null) {
      return PlaceholderPanel(
        icon: LumitIcon.audio,
        title: l10n.panelAudio,
        hint: l10n.selectACompositionFirst,
      );
    }
    return ListenableBuilder(
      listenable: ui.model,
      builder: (context, _) {
        final t = ThemeScope.of(context).theme;
        final layers = ui.model.heldLayers;
        _refreshAudio(layers);
        final sounding = [
          for (final entry in layers)
            if (_hasAudio[entry.layer.internallayerId.toString()] ?? false)
              entry,
        ];
        final revision = ui.model.revision;
        final asked = (comp.internalid, revision);
        if (revision == null || asked != _beatsAskedAt) {
          _beatsAskedAt = asked;
          _hasBeats = (beatGridOf(comp)?.byHand ?? false) ||
              markersOf(comp).any((m) => m.isBeat);
        }
        return Container(
          color: t.surface0,
          child: ListView(
            children: [
              _LevelsBlock(feed: _feed, ui: ui),
              _hair(t),
              // The pick is its own notifier: the model does not move when
              // a layer is picked, so this listens to it directly.
              ValueListenableBuilder<List<LayerReference>>(
                valueListenable: ui.selectedLayers,
                builder: (context, _, __) =>
                    _selectedLayer(context, t, ui, comp, sounding),
              ),
              _beatsHeading(context, t, ui, comp),
              if (_beatsOpen)
                _beats(context, t, ui, comp, [
                  for (final entry in sounding)
                    if (entry.info.kind != BridgeLayerKind.bus) entry,
                ]),
            ],
          ),
        );
      },
    );
  }

  Widget _hair(LumitTheme t) => Container(height: 1, color: t.hairline);

  Widget _label(LumitTheme t, String text) => SizedBox(
        width: audioLabelWidth,
        child: Text(text, style: t.body.copyWith(color: t.textMuted)),
      );

  /// A dropdown sized to what it says, standing at the start of the value
  /// column rather than stretched across the panel with its words centred.
  Widget _dropdown(Widget dropdown) => Flexible(
        child: Align(alignment: Alignment.centerLeft, child: dropdown),
      );

  Widget _beatsHeading(BuildContext context, LumitTheme t, LumitUiState ui,
          CompositionReference comp) =>
      GestureDetector(
        behavior: HitTestBehavior.opaque,
        onTap: () => setState(() => _beatsOpen = !_beatsOpen),
        onSecondaryTapUp: (e) => showMenuAt<void>(
          context: context,
          position: e.globalPosition,
          width: 200,
          rows: (close) => [
            MenuRow(
              key: const ValueKey<String>('beats-menu-generate'),
              onPressed: () {
                close(null);
                _generate(context, ui, comp);
              },
              child: Text(l10n.beatsGenerate),
            ),
            MenuRow(
              key: const ValueKey<String>('beats-menu-clear'),
              enabled: _hasBeats,
              onPressed: () {
                close(null);
                comp.clearBeatMarkers();
                ui.model.refresh();
              },
              child: MenuLabel(l10n.beatsClearGenerated, enabled: _hasBeats),
            ),
          ],
        ),
        child: Padding(
          padding: const EdgeInsets.fromLTRB(6, 6, 10, 6),
          child: Row(children: [
            HoverMark(
              builder: (context, lit) => SizedBox(
                width: 16,
                child: Center(
                  child: TwirlTurn(
                    open: _beatsOpen,
                    child: glyph.LumitIcon(
                      _beatsOpen ? LumitIcons.collapse : LumitIcons.expand,
                      size: iconSize,
                      colour: Color.lerp(t.textMuted, t.textPrimary, lit),
                    ),
                  ),
                ),
              ),
            ),
            const SizedBox(width: 2),
            Text(l10n.audioSectionBeats,
                style: t.body.copyWith(color: t.textSecondary)),
            const SizedBox(width: 8),
            Expanded(
              child: Align(
                alignment: Alignment.centerRight,
                child: HouseButton(
                  key: const ValueKey('beats-generate'),
                  small: true,
                  onPressed: () => _generate(context, ui, comp),
                  child: Text(l10n.beatsGenerate,
                      maxLines: 1,
                      softWrap: false,
                      overflow: TextOverflow.ellipsis),
                ),
              ),
            ),
          ]),
        ),
      );

  Widget _withOptions<T>(
    BuildContext context, {
    required List<T> options,
    required T current,
    required String Function(T) label,
    required ValueChanged<T> onPick,
    required Widget child,
  }) =>
      GestureDetector(
        behavior: HitTestBehavior.opaque,
        onSecondaryTapUp: (e) => showMenuAt<void>(
          context: context,
          position: e.globalPosition,
          width: 200,
          rows: (close) => [
            for (final option in options)
              MenuRow.option(
                onPressed: () {
                  close(null);
                  onPick(option);
                },
                child: MenuLabel(label(option), ticked: option == current),
              ),
          ],
        ),
        child: child,
      );

  void _sensitivityMenu(BuildContext context, Offset at) => showMenuAt<void>(
        context: context,
        position: at,
        width: 170,
        rows: (close) => [
          MenuRow(
            key: const ValueKey('beats-sensitivity-reset'),
            enabled: _sensitivity != 50,
            onPressed: () {
              close(null);
              setState(() => _sensitivity = 50);
            },
            child: MenuLabel(l10n.reset, enabled: _sensitivity != 50),
          ),
          const MenuDivider(),
          MenuRow(
            onPressed: () {
              close(null);
              Clipboard.setData(
                  ClipboardData(text: _sensitivity.round().toString()));
            },
            child: MenuLabel(l10n.paramMenuCopyValue),
          ),
          MenuRow(
            onPressed: () async {
              close(null);
              final data = await Clipboard.getData(Clipboard.kTextPlain);
              final parsed =
                  data?.text == null ? null : parseNumberField(data!.text!);
              if (parsed != null && mounted) {
                setState(() => _sensitivity = parsed.toDouble().clamp(0, 100));
              }
            },
            child: MenuLabel(l10n.paramMenuPasteValue),
          ),
        ],
      );

  Widget _beats(
    BuildContext context,
    LumitTheme t,
    LumitUiState ui,
    CompositionReference comp,
    List<BridgeLayerEntry> sounding,
  ) {
    final source = _sourceIn(ui);
    final grid = beatGridOf(comp);
    final bpmShown = _tappedBpm > 0 && _tappedComp == comp
        ? _tappedBpm
        : grid?.bpm ?? 0;
    final startMs = grid != null && grid.byHand
        ? (grid.phaseSeconds * 1000).round()
        : _phaseMs.round();
    String sourceName(String id) {
      if (id.isEmpty) return l10n.fxAudioThisComp;
      for (final entry in sounding) {
        if (entry.layer.internallayerId.toString() == id) {
          return entry.info.name;
        }
      }
      return l10n.fxAudioThisComp;
    }

    return Padding(
      padding: const EdgeInsets.fromLTRB(10, 0, 10, 8),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          _withOptions<String>(
            context,
            options: [
              '',
              for (final entry in sounding)
                entry.layer.internallayerId.toString(),
            ],
            current: source,
            label: sourceName,
            onPick: (v) => setState(() => _source = v),
            child: Row(children: [
              _label(t, l10n.beatsSource),
              _dropdown(
                BareDropdown<String>(
                  key: const ValueKey('beats-source'),
                  value: source,
                  options: [
                    '',
                    for (final entry in sounding)
                      entry.layer.internallayerId.toString(),
                  ],
                  label: sourceName,
                  onChanged: (v) => setState(() => _source = v),
                ),
              ),
            ]),
          ),
          const SizedBox(height: 6),
          GestureDetector(
            behavior: HitTestBehavior.opaque,
            onSecondaryTapUp: (e) => _sensitivityMenu(context, e.globalPosition),
            child: Row(children: [
              _label(t, l10n.beatsSensitivity),
              Expanded(
                child: HouseSlider(
                  key: const ValueKey('beats-sensitivity'),
                  value: _sensitivity,
                  min: 0,
                  max: 100,
                  decimals: 0,
                  // Fits beside its value readout at the panel's floor width;
                  // the slider does not stretch (its rail is its travel).
                  width: 110,
                  onChanged: (v) => setState(() => _sensitivity = v),
                ),
              ),
            ]),
          ),
          const SizedBox(height: 6),
          _withOptions<BeatRange>(
            context,
            options: BeatRange.values,
            current: _range,
            label: (r) => switch (r) {
              BeatRange.wholeComp => l10n.beatsRangeWholeComp,
              BeatRange.workArea => l10n.beatsRangeWorkArea,
            },
            onPick: (v) => setState(() => _range = v),
            child: Row(children: [
              _label(t, l10n.beatsRange),
              _dropdown(
                BareDropdown<BeatRange>(
                  key: const ValueKey('beats-range'),
                  value: _range,
                  options: BeatRange.values,
                  label: (r) => switch (r) {
                    BeatRange.wholeComp => l10n.beatsRangeWholeComp,
                    BeatRange.workArea => l10n.beatsRangeWorkArea,
                  },
                  onChanged: (v) => setState(() => _range = v),
                ),
              ),
            ]),
          ),
          const SizedBox(height: 6),
          Row(children: [
            _label(t, l10n.beatsMinSpacing),
            SizedBox(
              width: audioValueWidth,
              child: DragValueField(
                key: const ValueKey('beats-spacing'),
                value: _minSpacingMs.toDouble(),
                min: 0,
                max: 1000,
                decimals: 0,
                suffix: ' ms',
                onChanged: (v) =>
                    setState(() => _minSpacingMs = v.round().clamp(0, 1000)),
              ),
            ),
          ]),
          const SizedBox(height: 6),
          // Wraps rather than rows from here down: a docked-narrow panel
          // folds a line rather than painting outside its box.
          Wrap(
            spacing: 6,
            runSpacing: 4,
            crossAxisAlignment: WrapCrossAlignment.center,
            children: [
              Row(mainAxisSize: MainAxisSize.min, children: [
                _label(t, l10n.beatsBpm),
                SizedBox(
                  width: audioValueWidth,
                  child: DragValueField(
                    key: const ValueKey('beats-bpm'),
                    value: bpmShown,
                    min: 0,
                    max: 300,
                    decimals: 2,
                    resetTo: 0,
                    stageLive: false,
                    onChanged: (v) =>
                        _setBpm(ui, comp, v.toDouble().clamp(0, 300)),
                  ),
                ),
              ]),
              HouseButton(
                key: const ValueKey('beats-tap'),
                small: true,
                onPressed: () => _tap(ui, comp),
                child: Text(l10n.beatsTap),
              ),
              // The phase chips: the grid is right but early or late, which
              // only means anything once there is a grid. Ten milliseconds a
              // press, under half a frame at 60.
              if (bpmShown > 0) ...[
                HouseButton(
                  key: const ValueKey('beats-start'),
                  small: true,
                  onPressed: () => _setBpm(ui, comp, bpmShown,
                      startSeconds: rationalSeconds(
                          comp.timeOfFrame(frame: ui.playheadFrame.value))),
                  child: Text(l10n.beatsStartAtPlayhead),
                ),
                _phaseChip(t, ui, comp, '‹', -10),
                _phaseChip(t, ui, comp, '›', 10),
              ],
              // Where the nudges have put the grid, so a press is seen to do
              // something before Generate is run again.
              if (startMs != 0)
                Text(
                    '${startMs > 0 ? '+' : ''}$startMs ms',
                    key: const ValueKey('beats-phase'),
                    style: t.caption),
              if (bpmShown == 0) Text(l10n.beatsBpmAuto, style: t.caption),
            ],
          ),
          const SizedBox(height: 6),
          Row(children: [
            _label(t, l10n.beatsPerBar),
            SizedBox(
              width: audioValueWidth,
              child: DragValueField(
                key: const ValueKey('beats-per-bar'),
                value: grid?.beatsPerBar ?? _beatsPerBar,
                min: 1,
                max: 32,
                speed: 0.1,
                decimals: 0,
                resetTo: 4,
                onChanged: (v) =>
                    _setBeatsPerBar(ui, comp, grid, v.round().clamp(1, 32)),
              ),
            ),
          ]),
          if (_hasBeats) ...[
            const SizedBox(height: 8),
            Align(
              alignment: Alignment.centerLeft,
              child: HouseButton(
                key: const ValueKey('beats-clear'),
                small: true,
                onPressed: () {
                  comp.clearBeatMarkers();
                  ui.model.refresh();
                },
                child: Text(l10n.beatsClearGenerated),
              ),
            ),
          ],
        ],
      ),
    );
  }

  Widget _phaseChip(LumitTheme t, LumitUiState ui, CompositionReference comp,
          String glyphText, double deltaMs) =>
      HoverMark(
        builder: (context, lit) => GestureDetector(
          key: ValueKey('beats-phase-${deltaMs > 0 ? 'later' : 'earlier'}'),
          onTap: () => _nudge(ui, comp, deltaMs),
          child: LumitTooltip(
            message:
                deltaMs > 0 ? l10n.beatsPhaseLater : l10n.beatsPhaseEarlier,
            child: Container(
              padding: const EdgeInsets.symmetric(horizontal: 5),
              decoration: BoxDecoration(
                border: Border.all(color: t.hairlineStrong),
                borderRadius: BorderRadius.circular(t.tokens.rSm),
              ),
              child: Text(glyphText,
                  style: t.mono.copyWith(
                      fontSize: 10,
                      color:
                          Color.lerp(t.textSecondary, t.textPrimary, lit))),
            ),
          ),
        ),
      );

  /// Tap tempo (docs/09 §5): the median gap of the last taps becomes the BPM
  /// well's override. A pause of two seconds starts a fresh count.
  void _tap(LumitUiState ui, CompositionReference comp) {
    final now = DateTime.now();
    if (_taps.isNotEmpty &&
        (_tappedComp != comp ||
            now.difference(_taps.last) > const Duration(seconds: 2))) {
      _writeTapped(ui, comp);
      _dropTaps();
    }
    _tappedComp = comp;
    _taps.add(now);
    while (_taps.length > 9) {
      _taps.removeAt(0);
    }
    if (_taps.length < 2) return;
    final gaps = <int>[
      for (var i = 1; i < _taps.length; i++)
        _taps[i].difference(_taps[i - 1]).inMilliseconds,
    ]..sort();
    final median = gaps[gaps.length ~/ 2];
    if (median <= 0) return;
    setState(() {
      _tappedBpm =
          double.parse((60000.0 / median).clamp(30, 300).toStringAsFixed(2));
    });
    _tapWrite?.cancel();
    _tapWrite = Timer(const Duration(seconds: 2), () {
      if (ui.selectedComp == comp) {
        _writeTapped(ui, comp);
      } else {
        setState(_dropTaps);
      }
    });
  }

  void _dropTaps() {
    _tapWrite?.cancel();
    _tappedBpm = 0;
    _taps.clear();
  }

  void _writeTapped(LumitUiState ui, CompositionReference comp) {
    if (_tappedBpm > 0 && _tappedComp == comp) _setBpm(ui, comp, _tappedBpm);
  }

  void _setBpm(LumitUiState ui, CompositionReference comp, double bpm,
      {double? startSeconds}) {
    setState(_dropTaps);
    final grid = beatGridOf(comp);
    final held = grid != null && grid.byHand;
    if (bpm <= 0) {
      if (!held) return;
      writeBeatGrid(comp, null);
    } else {
      final found = [
        if (!held)
          for (final m in markersOf(comp))
            if (m.isBeat) rationalSeconds(m.time),
      ];
      writeBeatGrid(
          comp,
          BridgeBeatGrid(
            bpm: bpm,
            phaseSeconds: startSeconds ??
                (found.isEmpty ? grid?.phaseSeconds ?? 0 : found.reduce(min)),
            beatsPerBar: grid?.beatsPerBar ?? _beatsPerBar,
            byHand: true,
          ));
    }
    ui.model.refresh();
  }

  void _nudge(LumitUiState ui, CompositionReference comp, double deltaMs) {
    _writeTapped(ui, comp);
    final grid = beatGridOf(comp);
    if (grid == null || !grid.byHand) {
      setState(() => _phaseMs += deltaMs);
      return;
    }
    _setBpm(ui, comp, grid.bpm,
        startSeconds: grid.phaseSeconds + deltaMs / 1000);
  }

  void _setBeatsPerBar(LumitUiState ui, CompositionReference comp,
      BridgeBeatGrid? grid, int beatsPerBar) {
    setState(() => _beatsPerBar = beatsPerBar);
    if (grid == null || grid.beatsPerBar == beatsPerBar) return;
    writeBeatGrid(
        comp,
        BridgeBeatGrid(
          bpm: grid.bpm,
          phaseSeconds: grid.phaseSeconds,
          beatsPerBar: beatsPerBar,
          byHand: grid.byHand,
        ));
    ui.model.refresh();
  }

  String _sourceIn(LumitUiState ui) =>
      (_hasAudio[_source] ?? false) &&
              ui.model.heldLayers.any(
                  (e) => e.layer.internallayerId.toString() == _source)
          ? _source
          : '';

  void _generate(
      BuildContext context, LumitUiState ui, CompositionReference comp) {
    final source = _sourceIn(ui);
    _writeTapped(ui, comp);
    final options = BridgeBeatOptions(
      sourceLayer: source,
      sensitivityPercent: _sensitivity.round(),
      workAreaOnly: _range == BeatRange.workArea,
      minSpacingMs: _minSpacingMs,
      bpmOverride: 0,
      phaseMs: _phaseMs,
      beatsPerBar: beatGridOf(comp)?.beatsPerBar ?? _beatsPerBar,
    );
    // The card, the bar and the sentences are the shared runner's
    // (state/beats_notice.dart) — the same ones the Timeline and the
    // Composition menu show. Only the refusal for a named layer is the panel's
    // own: a mute or a solo cannot silence a layer picked by name, so blaming
    // them would send the reader to the wrong switch.
    runBeatDetection(
      app: context.read<LumitState>(),
      comp: comp,
      options: options,
      onFound: (_) => ui.model.refresh(),
      noSound: source.isEmpty ? null : l10n.beatsLayerNoSound,
    );
  }

  Widget _selectedLayer(
    BuildContext context,
    LumitTheme t,
    LumitUiState ui,
    CompositionReference comp,
    List<BridgeLayerEntry> sounding,
  ) {
    final selected = ui.selectedLayerIds;
    BridgeLayerEntry? entry;
    for (final candidate in ui.model.heldLayers) {
      if (selected.contains(candidate.layer.internallayerId)) {
        entry = candidate;
        break;
      }
    }
    final canSound = entry != null &&
        (_hasAudio[entry.layer.internallayerId.toString()] ?? false);
    // Nothing picked, nothing to show: the column closes up rather than saying
    // so.
    if (entry == null) return const SizedBox.shrink();
    final picked = entry;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        // The layer's audio menu from anywhere in its block, the buttons
        // included. A value keeps its own.
        GestureDetector(
          behavior: HitTestBehavior.opaque,
          onSecondaryTapUp: (e) => showMenuAt<void>(
            context: context,
            position: e.globalPosition,
            width: 200,
            rows: (close) => audioLayerRows(
              theme: t,
              comp: comp,
              app: context.read<LumitState>(),
              entry: picked,
              targets: audioMenuTargets(picked, sounding, selected),
              buses: [
                for (final l in ui.model.heldLayers)
                  if (l.info.kind == BridgeLayerKind.bus) l,
              ],
              frameOn: ui.frameOn,
              closeParent: () => close(null),
              onRename: () => setState(() => _rename =
                  TextEditingController(text: picked.info.name)),
              renameAction: null,
              duplicateAction: null,
              normaliseTargetDb: ui.workspace.normaliseTargetDb,
              onChanged: () {
                ui.model.refresh();
                comp.audioPrepare();
              },
            ),
          ),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              Padding(
                padding: const EdgeInsets.fromLTRB(10, 8, 10, 6),
                child: Row(children: [
                  Container(
                    width: 8,
                    height: 8,
                    decoration: BoxDecoration(
                      color: t.labelColour(picked.info.label),
                      borderRadius:
                          BorderRadius.circular(t.tokens.rSm),
                    ),
                  ),
                  const SizedBox(width: 6),
                  Expanded(
                    child: _rename != null
                        ? RowRenameField(
                            controller: _rename!,
                            onCommit: () => _endRename(picked, commit: true),
                            onCancel: () => _endRename(picked, commit: false),
                          )
                        : Text(
                            picked.info.name,
                            style: t.bodyPrimary,
                            maxLines: 1,
                            softWrap: false,
                            overflow: TextOverflow.ellipsis,
                          ),
                  ),
                ]),
              ),
              Entrance(
                key: ValueKey(
                    'audio-selected-in-${entry.layer.internallayerId}'),
                spec: _settled
                    ? ThemeScope.of(context).motion.reveal
                    : MotionSpec.still,
                rise: ThemeScope.of(context).motion.revealRise,
                child: _SelectedLayerBlock(
                  key: ValueKey(
                      'audio-selected-${entry.layer.internallayerId}'),
                  comp: comp,
                  entry: entry,
                  // A silent layer keeps the template buttons: *Drive with
                  // audio…* exists to move a visual layer's parameters with
                  // the music. It loses the rows that would be lying on it.
                  canSound: canSound,
                  sources: [
                    for (final e in sounding)
                      if (e.layer.internallayerId !=
                          entry.layer.internallayerId)
                        e,
                  ],
                  onChanged: () {
                    ui.model.refresh();
                    comp.audioPrepare();
                  },
                ),
              ),
            ],
          ),
        ),
        _hair(t),
      ],
    );
  }
}

/// The output's two bars and their scale, painted as one inside one
/// RepaintBoundary, the limiter's lamp, which shows only while lit and is its
/// own tiny widget under the clip listenable, and the loudness under them
/// with its last half minute drawn.
class _LevelsBlock extends StatelessWidget {
  final AudioMeterFeed feed;
  final LumitUiState ui;

  const _LevelsBlock({required this.feed, required this.ui});

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    return GestureDetector(
      behavior: HitTestBehavior.opaque,
      onSecondaryTapUp: (e) => showMenuAt<void>(
        context: context,
        position: e.globalPosition,
        width: 170,
        rows: (close) => meterRows(ui, () => close(null)),
      ),
      child: Padding(
        padding: const EdgeInsets.fromLTRB(10, 10, 10, 8),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Stack(
              children: [
                RepaintBoundary(
                  key: const ValueKey('levels-bars'),
                  child: SizedBox(
                    height: LevelBarsPainter.height,
                    width: double.infinity,
                    child: CustomPaint(
                      painter: LevelBarsPainter(
                        frame: feed.frame,
                        trough: t.m.inkAt(0.13),
                        edge: t.hairline,
                        body: t.success,
                        cap: t.warning,
                        hold: t.textPrimary,
                        text: t.mono.copyWith(fontSize: 9, color: t.textMuted),
                      ),
                    ),
                  ),
                ),
                Positioned(
                  right: 0,
                  bottom: 0,
                  child: ValueListenableBuilder<bool>(
                    valueListenable: feed.clipped,
                    builder: (context, lit, _) => IgnorePointer(
                      ignoring: !lit,
                      child: Opacity(
                        opacity: lit ? 1 : 0,
                        child: LumitTooltip(
                          message: l10n.mixerLimiterClipped,
                          child: HoverMark(
                            builder: (context, over) => GestureDetector(
                              key: const ValueKey('audio-clip-lamp'),
                              onTap: resetMeterPeaks,
                              child: Container(
                                width: 8,
                                height: 8,
                                decoration: BoxDecoration(
                                  color: Color.lerp(
                                      t.error, t.textPrimary, 0.35 * over),
                                  shape: BoxShape.circle,
                                ),
                              ),
                            ),
                          ),
                        ),
                      ),
                    ),
                  ),
                ),
              ],
            ),
            const SizedBox(height: 6),
            LoudnessReadout(feed: feed),
            const SizedBox(height: 8),
            LoudnessHistoryGraph(
                feed: feed, ui: ui, left: LevelBarsPainter._leftGutter),
          ],
        ),
      ),
    );
  }
}

/// The two horizontal bars with their dB numbers and the scale under them,
/// painted as one so a tick repaints one boundary and rebuilds nothing.
class LevelBarsPainter extends CustomPainter {
  static const double height = 36;
  static const double _barHeight = 6;
  static const double _rowStep = 12;
  static const double _leftGutter = 12;
  static const List<int> _scale = [-48, -36, -24, -12, 0];

  final ValueListenable<AudioMeterFrame> frame;
  final Color trough, edge, body, cap, hold;
  final TextStyle text;

  LevelBarsPainter({
    required this.frame,
    required this.trough,
    required this.edge,
    required this.body,
    required this.cap,
    required this.hold,
    required this.text,
  }) : super(repaint: frame);

  void _word(Canvas canvas, String words, Offset at,
      {TextAlign align = TextAlign.left, double width = 0}) {
    final painter = TextPainter(
      text: TextSpan(text: words, style: text),
      textDirection: TextDirection.ltr,
      textAlign: align,
    )..layout(minWidth: width);
    painter.paint(canvas, at);
  }

  /// The readout's room at the right: the widest reading in this face and
  /// a little more, so the bars take what is left and a number is never cut.
  late final double _rightGutter = () {
    final widest = TextPainter(
      text: TextSpan(text: '-00.0', style: text),
      textDirection: TextDirection.ltr,
    )..layout();
    final room = widest.width + 6;
    widest.dispose();
    return room;
  }();

  @override
  void paint(Canvas canvas, Size size) {
    final master = frame.value.master;
    _bar(canvas, size, 0, l10n.audioMeterLeft, master.rmsLeft, master.peakLeft,
        master.holdLeft);
    _bar(canvas, size, 1, l10n.audioMeterRight, master.rmsRight,
        master.peakRight, master.holdRight);
    final width = size.width - _leftGutter - _rightGutter;
    final tickTop = _rowStep * 2 - 2;
    for (final db in _scale) {
      final x = _leftGutter + width * (db + 60) / 60;
      canvas.drawRect(
          Rect.fromLTWH(x - 0.5, tickTop, 1, 2), Paint()..color = text.color!);
      final painter = TextPainter(
        text: TextSpan(text: '${db.abs()}', style: text),
        textDirection: TextDirection.ltr,
      )..layout();
      painter.paint(canvas, Offset(x - painter.width / 2, tickTop + 3));
    }
  }

  void _bar(Canvas canvas, Size size, int row, String side, double rms,
      double peak, double holdValue) {
    final width = size.width - _leftGutter - _rightGutter;
    final y = row * _rowStep + 2;
    _word(canvas, side, Offset(0, row * _rowStep));
    canvas.save();
    canvas.translate(_leftGutter, 0);
    final rect = Rect.fromLTWH(0, y, width, _barHeight);
    canvas.drawRect(rect, Paint()..color = trough);
    canvas.drawRect(
      Rect.fromLTWH(0, y, width * meterFraction(peak), _barHeight),
      Paint()..color = cap.withValues(alpha: 0.55),
    );
    canvas.drawRect(
      Rect.fromLTWH(0, y, width * meterFraction(rms), _barHeight),
      Paint()..color = body,
    );
    if (holdValue > 0) {
      canvas.drawRect(
        Rect.fromLTWH(width * meterFraction(holdValue) - 1, y, 1, _barHeight),
        Paint()..color = hold,
      );
    }
    canvas.restore();
    final db = amplitudeDb(peak);
    _word(
      canvas,
      db <= -60 ? l10n.volumeNegInf : db.toStringAsFixed(1),
      Offset(size.width - _rightGutter + 4, row * _rowStep),
      align: TextAlign.right,
      width: _rightGutter - 4,
    );
  }

  @override
  bool shouldRepaint(LevelBarsPainter old) =>
      old.frame != frame || old.body != body || old.text != text;
}

class _SelectedLayerBlock extends StatefulWidget {
  final CompositionReference comp;
  final BridgeLayerEntry entry;

  /// Whether the layer can make a sound. Off, the Volume, Pan and
  /// fade rows are not drawn — controls on a silent layer would be switches
  /// that switch nothing — and the template buttons stay.
  final bool canSound;

  final List<BridgeLayerEntry> sources;
  final VoidCallback onChanged;

  const _SelectedLayerBlock({
    super.key,
    required this.comp,
    required this.entry,
    required this.canSound,
    required this.sources,
    required this.onChanged,
  });

  @override
  State<_SelectedLayerBlock> createState() => _SelectedLayerBlockState();
}

class _SelectedLayerBlockState extends State<_SelectedLayerBlock> {
  static const double _newFadeSeconds = 0.5;

  /// The pot's live reading while it is being turned, or null at rest — the
  /// Mixer strip's own shape: the drag shows here and commits once on release.
  double? _dragPan;

  double? _dragVolume;

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    final ui = Provider.of<LumitUiState>(context, listen: false);
    final info = widget.entry.info;
    final layer = widget.entry.layer;

    return ValueListenableBuilder<int>(
      valueListenable: ui.playheadFrame,
      builder: (context, at, _) {
        final frame = ui.frameOn(layer, at);
        final volume = info.volumeDb;
        final pan = info.pan;
        final volumeValue = _dragVolume ??
            (volume is BridgeScalar_Static
                ? volume.field0
                : sampledScalar(volume, timeOfFrame(widget.comp, frame)));
        final panValue = _dragPan ??
            (pan is BridgeScalar_Static
                ? pan.field0
                : sampledScalar(pan, timeOfFrame(widget.comp, frame)));
        // The fades the layer already has, read off its Volume keys, so the
        // wells and chips say what is there rather than what was last typed.
        final fps = ui.model.fps;
        final slack = fps > 0 ? 0.5 / fps + 0.002 : 0.002;
        final fadeIn = fps <= 0
            ? null
            : audioFadeOf(volume,
                edgeSeconds: info.inFrame.toInt() / fps,
                rising: true,
                slack: slack);
        final fadeOut = fps <= 0
            ? null
            : audioFadeOf(volume,
                edgeSeconds: info.outFrame.toInt() / fps,
                rising: false,
                slack: slack);
        final volumeKeys = KeyframeControlsFrb(
          scalars: [volume],
          comp: widget.comp,
          onSeek: ui.scrubTo,
          rowKey: 'audio-volume',
          onWrite: (next) {
            layer.setVolumeDb(value: next.single);
            widget.onChanged();
          },
        );
        final panKeys = KeyframeControlsFrb(
          scalars: [pan],
          comp: widget.comp,
          onSeek: ui.scrubTo,
          rowKey: 'audio-pan',
          onWrite: (next) {
            layer.setPan(value: next.single);
            widget.onChanged();
          },
        );
        return Padding(
          padding: const EdgeInsets.fromLTRB(10, 0, 10, 10),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              if (widget.canSound) ...[
              ParamRowMenu(
                  menu: scalarRowMenu(context, volumeKeys,
                      layer: layer,
                      defaults: const [0],
                      control: ControlRow(widget.comp,
                          volumeControlRow(layer.internallayerId))),
                  child: Wrap(
                  runSpacing: 4,
                  crossAxisAlignment: WrapCrossAlignment.center,
                  children: [
                SizedBox(
                  width: audioLabelWidth,
                  child: Text(l10n.volume,
                      style: t.body.copyWith(color: t.textMuted)),
                ),
                SizedBox(
                  width: audioValueWidth,
                  child: volume is BridgeScalar_Expression
                      ? contentExpressionField(volume,
                          layer: layer,
                          comp: widget.comp,
                          frame: frame,
                          decimals: 1, onWrite: (next) {
                          layer.setVolumeDb(value: next);
                          widget.onChanged();
                        })
                      : DragValueField(
                    key: const ValueKey('audio-volume-db'),
                    value: volumeValue,
                    min: -60,
                    max: 12,
                    decimals: 1,
                    suffix: ' dB',
                    speed: 0.2,
                    onChanged: (v) =>
                        _commitVolume(volume, v.toDouble(), frame),
                    onChangeLive: (v) =>
                        setState(() => _dragVolume = v.toDouble()),
                    onChangeEnd: (v) =>
                        _commitVolume(volume, v.toDouble(), frame),
                    onDragCancel: () => setState(() => _dragVolume = null),
                  ),
                ),
                const SizedBox(width: 6),
                volumeKeys,
              ])),
              const SizedBox(height: 6),
              ParamRowMenu(
                  menu: scalarRowMenu(context, panKeys,
                      layer: layer, defaults: const [0]),
                  child: Wrap(
                  runSpacing: 4,
                  crossAxisAlignment: WrapCrossAlignment.center,
                  children: [
                SizedBox(
                  width: audioLabelWidth,
                  child: Text(l10n.audioPan,
                      style: t.body.copyWith(color: t.textMuted)),
                ),
                SizedBox(
                  width: audioValueWidth,
                  child: pan is BridgeScalar_Expression
                      ? contentExpressionField(pan,
                          layer: layer,
                          comp: widget.comp,
                          frame: frame,
                          decimals: 0, onWrite: (next) {
                          layer.setPan(value: next);
                          widget.onChanged();
                        })
                      : DragValueField(
                    key: const ValueKey('audio-pan-value'),
                    value: panValue,
                    reading: (v) => panLabel(v.toDouble()),
                    min: -100,
                    max: 100,
                    decimals: 0,
                    speed: 0.5,
                    onChanged: (v) => _commitPan(pan, v.toDouble(), frame),
                    onChangeLive: (v) =>
                        setState(() => _dragPan = v.toDouble()),
                    onChangeEnd: (v) => _commitPan(pan, v.toDouble(), frame),
                    onDragCancel: () => setState(() => _dragPan = null),
                  ),
                ),
                const SizedBox(width: 6),
                panKeys,
                if (pan is! BridgeScalar_Expression) ...[
                const SizedBox(width: 6),
                PanPot(
                  key: const ValueKey('audio-pan-pot'),
                  value: panValue,
                  onLive: (v) => setState(() => _dragPan = v),
                  onCommit: (v) => _commitPan(pan, v, frame),
                  onCancel: () => setState(() => _dragPan = null),
                ),
                ],
              ])),
              const SizedBox(height: 6),
              _fadeRow(
                t,
                key: 'fade-in',
                label: l10n.audioFadeIn,
                rising: true,
                fade: fadeIn,
              ),
              const SizedBox(height: 6),
              _fadeRow(
                t,
                key: 'fade-out',
                label: l10n.audioFadeOut,
                rising: false,
                fade: fadeOut,
              ),
              const SizedBox(height: 10),
              ],
              Wrap(spacing: 8, runSpacing: 4, children: [
                HouseButton(
                  key: const ValueKey('audio-drive'),
                  small: true,
                  onPressed: () => _pickDriveTarget(context),
                  child: Text(l10n.audioDriveWith),
                ),
                Builder(
                  builder: (button) => HouseButton(
                    key: const ValueKey('audio-duck'),
                    small: true,
                    onPressed: () => _lowerBehind(button),
                    child: Text(l10n.audioDuckUnder),
                  ),
                ),
              ]),
              if (_duckLine(ui) case final line?)
                Padding(
                  padding: const EdgeInsets.only(top: 6),
                  child: Builder(
                    builder: (anchor) => HoverMark(
                      builder: (context, lit) => GestureDetector(
                        key: const ValueKey('audio-duck-line'),
                        behavior: HitTestBehavior.opaque,
                        onTap: () => _lowerBehind(anchor),
                        child: Text(line,
                            maxLines: 1,
                            overflow: TextOverflow.ellipsis,
                            style: t.body.copyWith(
                                color: Color.lerp(
                                    t.textSecondary, t.textPrimary, lit))),
                      ),
                    ),
                  ),
                ),
            ],
          ),
        );
      },
    );
  }

  /// A fade well and its three curve buttons. The well holds the length, or
  /// nought at an end with no fade, and a button the shape, and either writes
  /// the fade there and then. A button is lit only while the layer has a fade at
  /// that end, and a length of 0 takes the fade away.
  Widget _fadeRow(
    LumitTheme t, {
    required String key,
    required String label,
    required bool rising,
    required AudioFade? fade,
  }) {
    final shape = fade?.shape;
    final seconds = fade?.seconds ?? 0.0;
    Widget chip(String name, BridgeFadeShape option,
            double Function(double) gain) =>
        LumitTooltip(
          message: name,
          child: HoverMark(
            builder: (context, lit) => GestureDetector(
              key: ValueKey('$key-${option.name}'),
              behavior: HitTestBehavior.opaque,
              onTap: () => _writeFade(
                  rising: rising,
                  fade: fade,
                  seconds: fade == null ? _newFadeSeconds : seconds,
                  shape: option),
              child: Container(
                width: 22,
                height: 18,
                alignment: Alignment.center,
                color: shape == option ? t.m.fill : t.m.inkAt(0),
                child: FadeCurveGlyph(
                  gain: gain,
                  falling: !rising,
                  colour: shape == option
                      ? t.textPrimary
                      : Color.lerp(t.textMuted, t.textPrimary, lit),
                ),
              ),
            ),
          ),
        );
    return Wrap(
      spacing: 0,
      runSpacing: 4,
      crossAxisAlignment: WrapCrossAlignment.center,
      children: [
        SizedBox(
          width: audioLabelWidth,
          child: Text(label, style: t.body.copyWith(color: t.textMuted)),
        ),
        SizedBox(
          width: audioValueWidth,
          child: DragValueField(
            key: ValueKey('$key-seconds'),
            value: seconds,
            min: 0,
            max: 60,
            decimals: 2,
            suffix: ' s',
            speed: 0.02,
            onChanged: (v) => _writeFade(
                rising: rising,
                fade: fade,
                seconds: v.toDouble(),
                shape: shape ?? BridgeFadeShape.ease),
          ),
        ),
        const SizedBox(width: 6),
        Container(
          decoration: BoxDecoration(
            border: Border.all(color: t.hairline),
            borderRadius: BorderRadius.circular(t.tokens.rSm),
          ),
          clipBehavior: Clip.antiAlias,
          child: Row(mainAxisSize: MainAxisSize.min, children: [
            chip(l10n.fadeShapeEase, BridgeFadeShape.ease,
                (u) => u * u * (3 - 2 * u)),
            chip(l10n.fadeShapeLinear, BridgeFadeShape.linear, (u) => u),
            chip(l10n.fadeShapeExponential, BridgeFadeShape.exponential,
                (u) => 1 - (1 - u) * (1 - u) * (1 - u)),
          ]),
        ),
      ],
    );
  }

  /// Write a fade at one end, as one undo step. The old fade's pair of keys
  /// comes off first, so a shorter fade does not leave the old far key behind
  /// and the new one rises to the layer's real level rather than to a point
  /// halfway up the old ramp.
  void _writeFade({
    required bool rising,
    required AudioFade? fade,
    required double seconds,
    required BridgeFadeShape shape,
  }) {
    final layer = widget.entry.layer;
    final volume = widget.entry.info.volumeDb;
    asOneUndoStep(Provider.of<LumitState>(context, listen: false).project, () {
      try {
        if (fade != null && volume is BridgeScalar_Keyframed) {
          final keys = volume.field0;
          final loud = rising ? fade.first + 1 : fade.first;
          final beyond = rising ? loud + 1 : loud - 1;
          final shared = beyond >= 0 &&
              beyond < keys.length &&
              keys[beyond].value != keys[loud].value;
          final rest = [
            for (final (i, key) in keys.indexed)
              if (i != loud && i != (rising ? fade.first : loud + 1) ||
                  i == loud && shared)
                key,
          ];
          layer.setVolumeDb(
              value: rest.isEmpty
                  ? BridgeScalar.static_(fade.level)
                  : BridgeScalar.keyframed(rest));
        }
        if (seconds > 0) {
          rising
              ? layer.fadeIn(seconds: seconds, shape: shape)
              : layer.fadeOut(seconds: seconds, shape: shape);
        }
      } catch (_) {
        // A fade longer than the layer, or a locked layer: nothing written.
      }
    });
    widget.onChanged();
  }

  void _commitVolume(BridgeScalar scalar, double value, int frame) {
    widget.entry.layer.setVolumeDb(
      value: scalarWithValueAt(scalar, value, widget.comp, frame),
    );
    setState(() => _dragVolume = null);
    widget.onChanged();
  }

  void _commitPan(BridgeScalar scalar, double value, int frame) {
    widget.entry.layer.setPan(
      value: scalarWithValueAt(scalar, value, widget.comp, frame),
    );
    setState(() => _dragPan = null);
    widget.onChanged();
  }

  void _pickDriveTarget(BuildContext context) {
    final layer = widget.entry.layer;
    final BridgeLayerGraph graph;
    try {
      graph = layer.getGraph();
    } catch (_) {
      _sayChainRefused();
      return;
    }
    final targets = <(String, BridgeInputRef)>[];
    for (final node in graph.nodes) {
      if (node.node is! BridgeNodeRef_Effect) continue;
      for (final port in node.inputs) {
        if (port.portType != BridgePortType.number || port.wired) continue;
        targets.add((
          '${engineLabel(node.customName ?? node.label)} › ${engineLabel(port.label)}',
          BridgeInputRef.param(node: node.node, port: port.id),
        ));
      }
    }
    _menu(
      context,
      empty: l10n.audioDriveNoTargets,
      rows: [
        for (final (label, target) in targets)
          (label, () => _stageChain(target: target, inverted: false)),
      ],
    );
  }

  void _lowerBehind(BuildContext anchor) => showLowerBehind(
        anchor: anchor,
        entry: widget.entry,
        sources: widget.sources,
        onChanged: widget.onChanged,
      );

  String? _duckLine(LumitUiState ui) {
    final duck = widget.entry.info.duck;
    if (duck == null) return null;
    for (final e in ui.model.heldLayers) {
      if (e.layer.internallayerId != duck.behind) continue;
      final db = duck.depthDb;
      return l10n.audioDuckLine(e.info.name,
          db.toStringAsFixed(db == db.roundToDouble() ? 0 : 1));
    }
    return null;
  }

  void _menu(
    BuildContext context, {
    required String empty,
    required List<(String, VoidCallback)> rows,
  }) {
    final t = ThemeScope.of(context).theme;
    final box = context.findRenderObject() as RenderBox?;
    final at = box == null
        ? Offset.zero
        : box.localToGlobal(box.size.bottomLeft(Offset.zero));
    showLumitPopup<void>(
      context: context,
      position: at,
      builder: (close) => FloatSurface(
        child: IntrinsicWidth(
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              if (rows.isEmpty)
                Padding(
                  padding: const EdgeInsets.all(8),
                  child: Text(empty, style: t.small),
                ),
              for (final (label, act) in rows)
                MenuRow(
                  onPressed: () {
                    close(null);
                    act();
                  },
                  child: Padding(
                    padding:
                        const EdgeInsets.symmetric(horizontal: 10, vertical: 4),
                    child: Text(label, style: t.body),
                  ),
                ),
            ],
          ),
        ),
      ),
    );
  }

  /// Stage the template through the shared chain: three drivers, three wires,
  /// one `setGraph`, so the whole gesture is one undo step and the Graph panel
  /// shows exactly what was built.
  void _stageChain({
    required BridgeInputRef target,
    required bool inverted,
    UuidValue? listenTo,
  }) {
    final ok = stageAudioChain(
      layer: widget.entry.layer,
      target: target,
      inverted: inverted,
      listenTo: listenTo,
    );
    if (!ok) {
      _sayChainRefused();
      return;
    }
    widget.onChanged();
  }

  /// The one word a refused template gets.
  ///
  /// Reading the graph, minting the three drivers and committing the wiring can
  /// each refuse — a layer that has gone, a driver name this build does not
  /// know, wiring the engine will not take — and all three used to `return`
  /// without a sound, so the button read as dead. Which of the three it was is
  /// not something the user can act on differently, and a `BridgeError` reaches
  /// Dart as an opaque handle anyway, so they share a sentence.
  void _sayChainRefused() {
    if (!mounted) return;
    Provider.of<LumitState>(context, listen: false)
        .postNotice(l10n.audioChainNotBuilt);
  }
}
