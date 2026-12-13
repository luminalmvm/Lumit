// The Audio timeline's rows: what a track is made of, and the outline row that
// draws its head (docs/impl/audio-timeline.md §5).
//
// The panel beside this file draws two halves over one time axis, and both of
// them walk the list [audioTimelineTracks] returns - so a track's height is one
// answer rather than two that have to agree. A track stands two lane rows tall
// until its bottom edge is dragged, and grows by the rows its twirl opens.

import 'package:flutter/gestures.dart' show kPrimaryButton, kSecondaryButton;
import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';

import '../icons/icons.dart';
import '../icons/lumit_icon.dart' as glyph;
import '../icons/lumit_icons.dart';
import '../l10n/strings.dart';
import '../state/timeline_columns.dart';
import '../theme/theme.dart';
import '../widgets/controls.dart';
import '../widgets/name_direction.dart';
import 'automation_lane.dart';
import 'automation_mode_chip.dart';
import 'graph_maths.dart' show rationalSeconds;
import 'layer_fold_frb.dart';
import 'spectral_lane_frb.dart';
import 'timeline_metrics_frb.dart';
import 'timeline_extras_frb.dart'
    show TimelineAxis, iconForKind, rowSelectionFill;
import 'timeline_outline_row_frb.dart' show RowRenameField;
import 'volume_band_frb.dart' show volumeBandFloorDb;

const double audioTrackChipWidth = 22;

/// How many lane rows a track may stand on. Two to begin with, which is the
/// height the board draws and enough for a wave to read; eight at the most,
/// which is as far as the drag on the row's bottom edge takes it
/// (docs/impl/audio-timeline.md §5).
const int audioTrackMinRows = 2;
const int audioTrackMaxRows = 8;

const double audioLaneIndent = outlineGap +
    switchCellWidth * 3 +
    automationChipWidth +
    outlineGap +
    8;

/// One track of the Audio timeline: a layer that can make a sound, the rows
/// its twirl shows, and how tall the pair makes it.
///
/// The layer Timeline's [LayerRow] is not reused: that row carries a picture
/// edit's answers - the group header it draws, the sequence view's room, the
/// switches a kind can use - and a track carries none of them. What the two do
/// share is the rule that **one list decides the height**, which is why both
/// halves of this table read this one.
class AudioTrackRow {
  final BridgeLayerEntry entry;
  final String id;

  final bool open;

  /// Drawn faded and deaf to the pointer: the row carries a picture as well as
  /// sound, so it is read here and worked on once its audio is detached
  /// ([audioTimelineDims]).
  final bool dimmed;

  final List<AutomationLane> lanes;

  /// The rows this track's own twirl shows: the Effects heading and the rack
  /// under it. Held whether the twirl is open or shut, because a keyframe is
  /// somewhere in time whether or not its row is on screen and a drag can
  /// still land on it.
  final List<LayerFoldRow> foldRows;

  final List<LayerFoldRow> clipRows;

  /// One lane row, `t.density.laneRow` - carried rather than looked up, so the
  /// arithmetic that has no `BuildContext` still answers the same.
  final double rowHeight;

  /// How many lane rows this track itself stands on, before its twirl adds
  /// anything. Its own, because how tall a wave has to be to read is a
  /// judgement per track: the drag on the row's bottom edge sets it.
  final int rows;

  const AudioTrackRow({
    required this.entry,
    required this.id,
    required this.open,
    required this.dimmed,
    required this.foldRows,
    this.lanes = const [],
    this.clipRows = const [],
    required this.rowHeight,
    this.rows = audioTrackMinRows,
  });

  List<LayerFoldRow> get allRows => [...foldRows, ...clipRows];

  /// What is drawn: the track's own rows while its twirl is open, and the open
  /// clips' rows either way, because a clip's twirl answers for itself.
  List<LayerFoldRow> get drawnRows =>
      open ? [...foldRows, ...clipRows] : clipRows;

  List<AutomationLane> get drawnLanes => open ? lanes : const [];

  double get laneHeight => rowHeight * rows;

  double get lanesHeight =>
      drawnLanes.fold<double>(0, (sum, lane) => sum + lane.height);

  double get height =>
      laneHeight + lanesHeight + rowHeight * drawnRows.length;
}

/// The rows under a track's lanes: the **Effects** heading, its rows while the
/// track carries an audio effect, and the rows of whichever clips on it are
/// twirled open, in track order. Volume, Pan and the sends are lanes
/// ([automationLanesOf]), not rows.
///
/// Built from [layerFoldRows] and filtered, rather than written out again, so
/// the two panels cannot drift on what a parameter row is. There is no Audio
/// heading and no Waveform twirl here - the wave is on the lane. The heading's
/// own path is held open on the way in so the rack's rows come through.
List<LayerFoldRow> audioTimelineFoldRows({
  required BridgeLayerEntry entry,
  required Set<String> open,
}) {
  final id = entry.layer.internallayerId.toString();
  final audio = {
    for (final fx in entry.info.effects)
      if (fx.audio) fx.id.toString(),
  };
  final built = layerFoldRows(
    entry: entry,
    open: {...open, audioPath(id)},
    hasAudio: true,
  );
  // The Effects heading, one step in from the twirl now that no Audio heading
  // stands over it. It stands whether or not the track holds a plugin yet,
  // because the glyph that fills the rack is on it: a heading that appeared
  // only once there was something under it would be a door with no handle.
  // Built here rather than taken from [layerFoldRows], which leaves it out
  // while a layer's stack is empty.
  final effects = <LayerFoldRow>[
    FoldGroupRow(
      path: effectsPath(id),
      label: l10n.workspaceEffects,
      open: open.contains(effectsPath(id)),
      depth: 1,
    ),
  ];
  for (final row in built) {
    switch (row) {
      case FoldGroupRow(
            :final path,
            :final label,
            open: final isOpen,
            :final named
          )
          when audio.contains(effectIdOfPath(path)):
        effects.add(FoldGroupRow(
            path: path, label: label, open: isOpen, depth: 2, named: named));
      // A group of an audio effect's rows, and its Compositing fold, as the
      // layer Timeline lists them.
      case FoldGroupRow(:final path)
          when audio.any((fx) =>
              path.startsWith(effectGroupPath(effectPath(id, fx), ''))):
        effects.add(row);
      case FoldEffectParamRow(
            :final info,
            :final param,
            :final value,
            :final driven
          )
          when audio.contains(info.id.toString()):
        effects.add(
            FoldEffectParamRow(info, param, value,
                depth: row.depth, driven: driven));
      default:
        break;
    }
  }
  return effects;
}

/// The rows the clips on a track show, in track order.
///
/// A clip's own twirl decides, so this is already only what is asked for -
/// [clipFoldRows] hands back nothing for a clip that is shut. Kept apart from
/// the track's own rows because the two twirls are separate: a clip can be open
/// under a track that is not.
List<LayerFoldRow> audioTimelineClipRows({
  required BridgeLayerEntry entry,
  required Set<String> open,
}) =>
    [
      for (final clip in entry.info.clips)
        ...clipFoldRows(clip: clip, open: open),
    ];

/// Every track the Audio timeline draws, in stack order.
///
/// [layers] and [dimmed] come from `timelineViewLayers(audioTimeline: true)`,
/// which is the rule for which layers are tracks at all. [trackRows] holds
/// how tall each track and each lane has been dragged, by track id and by
/// lane id.
List<AudioTrackRow> audioTimelineTracks({
  required List<BridgeLayerEntry> layers,
  required Set<String> dimmed,
  required Set<String> open,
  required double rowHeight,
  Map<String, int> trackRows = const {},
  Map<String, String> busNames = const {},
}) {
  final out = <AudioTrackRow>[];
  for (final entry in layers) {
    final id = entry.layer.internallayerId.toString();
    out.add(AudioTrackRow(
      entry: entry,
      id: id,
      open: open.contains(id),
      dimmed: dimmed.contains(id),
      foldRows: audioTimelineFoldRows(entry: entry, open: open),
      lanes: automationLanesOf(
          entry: entry,
          rowHeight: rowHeight,
          rows: trackRows,
          busNames: busNames),
      clipRows: audioTimelineClipRows(entry: entry, open: open),
      rowHeight: rowHeight,
      rows: trackRows[id] ?? audioTrackMinRows,
    ));
  }
  return out;
}

/// The head of one track in the outline: mute, solo, the fx switch, the
/// automation mode, the twirl, the number, the name (a bus's after the bus
/// glyph), and at the right edge the lane picture's switch, or on a faded
/// picture row *Detach audio*.
///
/// As tall as its track's own band, which is the height before the twirl adds
/// anything and what the drag on the row's bottom edge sets.
class AudioTrackOutlineRow extends StatelessWidget {
  final CompositionReference comp;
  final AudioTrackRow track;

  final int index;
  final LaneMode laneMode;

  /// This track's layer is in the shell's selection, so the Effect controls
  /// panel is showing it. The name reads at full strength for it, as a
  /// selected layer's does in the layer Timeline.
  final bool selected;

  /// The rename editor's text while this track is being named, null the rest
  /// of the time. Held by the panel, because Enter is the panel's key and this
  /// row is a plain view of what it says.
  final TextEditingController? rename;
  final VoidCallback onToggleOpen;
  final VoidCallback onCycleLaneMode;
  final VoidCallback onDetach;
  final ValueChanged<int> onSelect;
  final VoidCallback onRenameCommit;
  final VoidCallback onRenameCancel;
  final VoidCallback onChanged;
  final Widget? recording;

  final ValueChanged<double>? onResize;

  /// A press on that edge, before any travel. What a drag ends short of a
  /// whole lane row is carried, and a new drag must not spend it.
  final VoidCallback? onResizeStart;

  final VoidCallback? onResizeReset;

  const AudioTrackOutlineRow({
    super.key,
    required this.comp,
    required this.track,
    required this.index,
    required this.laneMode,
    required this.selected,
    this.rename,
    required this.onToggleOpen,
    required this.onCycleLaneMode,
    required this.onDetach,
    required this.onSelect,
    required this.onRenameCommit,
    required this.onRenameCancel,
    required this.onChanged,
    this.recording,
    this.onResize,
    this.onResizeStart,
    this.onResizeReset,
  });

  /// One switch cell, drawn and written exactly as the layer Timeline's outline
  /// draws and writes it: the glyph flips where it has a pair, the state is the
  /// two strengths, and the click is one `set_switch_on_layers` and so one undo
  /// step. Only this row's own layer is in the batch - the Audio timeline has
  /// no multiple selection yet.
  Widget _switch(
    LumitTheme t,
    String name,
    bool on,
    BridgeLayerSwitch which, {
    String? mark,
    String? offMark,
    LumitIcon? icon,
    required String tip,
  }) {
    final usual = which == BridgeLayerSwitch.solo ? !on : on;
    final ink = usual
        ? t.textMuted
        : which == BridgeLayerSwitch.solo
            ? t.accent
            : t.warning;
    return LumitTooltip(
      message: tip,
      child: HoverMark(
        builder: (context, lit) {
          final lifted = usual ? Color.lerp(ink, t.textPrimary, lit)! : ink;
          return GestureDetector(
            key: ValueKey<String>('atl-$name-${track.id}'),
            behavior: HitTestBehavior.opaque,
            onTap: () {
              try {
                comp.setSwitchOnLayers(
                  clicked: track.entry.layer.internallayerId,
                  layers: [track.entry.layer.internallayerId],
                  switch_: which,
                  on_: !on,
                );
              } catch (_) {}
              onChanged();
            },
            child: SizedBox(
              width: switchCellWidth,
              height: t.density.laneRow,
              child: Center(
                child: mark != null
                    ? glyph.LumitIcon(on || offMark == null ? mark : offMark,
                        size: iconSize, colour: lifted)
                    : lumitIcon(icon!, size: iconSize, color: lifted),
              ),
            ),
          );
        },
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    final info = track.entry.info;
    final switches = info.switches;
    return SizedBox(
      height: track.laneHeight,
      child: AudioRowGround(
        selected: selected && !track.dimmed,
        builder: (over) => Stack(children: [
        Positioned(
          key: ValueKey<String>('atl-label-${track.id}'),
          left: 0,
          top: 0,
          bottom: 0,
          width: 4,
          child: ColoredBox(color: t.labelColour(info.label)),
        ),
        Positioned.fill(
            child: Padding(
          padding: const EdgeInsets.only(
              left: outlineGap, right: outlineRowTrailing),
          child: Row(
            children: [
              // Everything but the trailing cell fades and goes deaf on a
              // picture row. The cell itself does not: *Detach audio* is the
              // one control that undoes the dimming, so it has to stay
              // reachable.
              Expanded(
                child: dimmedIf(
                  track.dimmed,
                  Listener(
                    behavior: HitTestBehavior.opaque,
                    onPointerDown: (e) {
                      if (e.buttons == kSecondaryButton) onSelect(e.buttons);
                    },
                    child: GestureDetector(
                      behavior: HitTestBehavior.opaque,
                      onTap: () => onSelect(kPrimaryButton),
                      child: _head(t, info, switches),
                    ),
                  ),
                ),
              ),
              if (recording != null) recording!,
              const SizedBox(width: outlineGap),
              if (track.dimmed)
                _detach(t)
              else if (track.entry.info.kind == BridgeLayerKind.bus)
                const SizedBox(width: audioTrackChipWidth)
              else
                _laneChip(t, over),
            ],
          ),
        )),
        if (onResize != null)
          RowResizeEdge(
            key: ValueKey<String>('atl-resize-${track.id}'),
            onResize: onResize!,
            onResizeStart: onResizeStart,
            onResizeReset: onResizeReset,
          ),
      ]),
      ),
    );
  }

  Widget _head(
          LumitTheme t, BridgeLayerInfo info, BridgeLayerSwitches switches) =>
      Row(children: [
        _switch(t, 'audible', switches.audible, BridgeLayerSwitch.audible,
            mark: LumitIcons.audio,
            offMark: LumitIcons.muted,
            tip: switches.audible ? l10n.switchAudible : l10n.switchMuted),
        _switch(t, 'solo', switches.solo, BridgeLayerSwitch.solo,
            mark: LumitIcons.solo,
            offMark: LumitIcons.solo,
            tip: switches.solo ? l10n.switchSoloed : l10n.switchSolo),
        _switch(t, 'fx', switches.fx, BridgeLayerSwitch.fx,
            icon: LumitIcon.fx,
            tip: switches.fx
                ? l10n.switchEffectsOn
                : l10n.switchEffectsBypassed),
        AutomationModeChip(
          id: track.id,
          mode: info.automationMode,
          keyed: track.lanes.any((lane) => lane.keys.isNotEmpty),
          onPick: (mode) {
            try {
              track.entry.layer.setAutomationMode(mode: mode);
            } catch (_) {}
            onChanged();
          },
        ),
        const SizedBox(width: outlineGap),
        // The twirl has its own gesture, so opening a track does not also
        // pick it.
        LumitTooltip(
          message: track.open ? l10n.tipHideProperties : l10n.tipProperties,
          child: HoverMark(
            builder: (context, lit) => GestureDetector(
              key: ValueKey<String>('atl-twirl-${track.id}'),
              behavior: HitTestBehavior.opaque,
              onTap: onToggleOpen,
              child: SizedBox(
                width: 16,
                height: t.density.laneRow,
                child: Center(
                  child: TwirlTurn(
                    open: track.open,
                    child: glyph.LumitIcon(
                      track.open ? LumitIcons.collapse : LumitIcons.expand,
                      size: iconSize,
                      colour: track.open
                          ? t.textPrimary
                          : Color.lerp(t.textMuted, t.textPrimary, lit),
                    ),
                  ),
                ),
              ),
            ),
          ),
        ),
        const SizedBox(width: identityGap),
        SizedBox(
          width: numberCellWidth,
          child: Text('${index + 1}',
              style: t.mono.copyWith(fontSize: 10, color: t.textMuted),
              maxLines: 1,
              softWrap: false,
              overflow: TextOverflow.visible),
        ),
        const SizedBox(width: identityGap),
        if (info.kind == BridgeLayerKind.bus)
          Padding(
            padding: const EdgeInsetsDirectional.only(end: 4),
            child: lumitIcon(iconForKind(BridgeLayerKind.bus),
                size: iconSize, color: t.textMuted),
          ),
        Expanded(
          child: rename == null
              ? Text(
                  info.name,
                  key: ValueKey<String>('atl-name-${track.id}'),
                  style: selected ? t.bodyPrimary : t.body,
                  textDirection: nameDirection(info.name),
                  textAlign: TextAlign.left,
                  overflow: TextOverflow.ellipsis,
                )
              : RowRenameField(
                  key: ValueKey<String>('atl-rename-${track.id}'),
                  controller: rename!,
                  onCommit: onRenameCommit,
                  onCancel: onRenameCancel,
                ),
        ),
      ]);

  /// A faded picture row wears this where every other track wears its lane
  /// switch: its sound cannot be mixed here until it stands on a track of its
  /// own.
  ///
  /// Outside the dimming, deliberately - the row is deaf to the pointer, and
  /// the one control that undoes that has to stay reachable.
  Widget _detach(LumitTheme t) => LumitTooltip(
        message: l10n.menuDetachAudio,
        child: HoverMark(
          builder: (context, lit) => GestureDetector(
            key: ValueKey<String>('atl-detach-${track.id}'),
            behavior: HitTestBehavior.opaque,
            onTap: onDetach,
            child: SizedBox(
              width: audioTrackChipWidth,
              child: Center(
                child: glyph.LumitIcon(LumitIcons.unlink,
                    size: iconSize,
                    colour: Color.lerp(t.textSecondary, t.textPrimary, lit)),
              ),
            ),
          ),
        ),
      );

  /// Which picture this track's lane draws. **Wave and Spectral only**: the
  /// stack is a setting of the layer Timeline's lanes, and this panel's switch
  /// is its own state, so a choice here does not change a lane there.
  ///
  /// Wave is what every lane draws until told otherwise, so its glyph waits for
  /// the pointer. A spectral lane keeps its own up, being the different one.
  Widget _laneChip(LumitTheme t, bool over) {
    final spectral = laneMode == LaneMode.spectral;
    return LumitTooltip(
      message: switch (laneMode) {
        LaneMode.wave => l10n.laneModeWave,
        LaneMode.stack => l10n.laneModeStack,
        LaneMode.spectral => l10n.laneModeSpectral,
      },
      child: HoverMark(
        builder: (context, lit) => GestureDetector(
          key: ValueKey<String>('atl-lane-mode-${track.id}'),
          behavior: HitTestBehavior.opaque,
          onTap: onCycleLaneMode,
          child: Center(
            child: Opacity(
              opacity: laneMode != LaneMode.wave || over ? 1 : 0,
              child: Container(
                width: audioTrackChipWidth,
                height: iconSize,
                alignment: Alignment.center,
                child: CustomPaint(
                  size: const Size.square(iconSize),
                  painter: LaneGlyphPainter(
                    spectral: spectral,
                    colour: spectral
                        ? t.accent
                        : Color.lerp(t.textMuted, t.textPrimary, lit)!,
                  ),
                ),
              ),
            ),
          ),
        ),
      ),
    );
  }
}

class LaneGlyphPainter extends CustomPainter {
  final bool spectral;
  final Color colour;

  const LaneGlyphPainter({required this.spectral, required this.colour});

  @override
  void paint(Canvas canvas, Size size) {
    final paint = Paint()
      ..color = colour
      ..strokeWidth = 1.5
      ..strokeCap = StrokeCap.round;
    final u = size.shortestSide / 16;
    if (spectral) {
      for (var row = 0; row < 3; row++) {
        for (var col = 0; col < 4; col++) {
          if (col > 3 - row || (row == 2 && col == 1)) continue;
          canvas.drawCircle(
              Offset((3.5 + col * 3) * u, (12.5 - row * 4.5) * u), 1.1 * u, paint);
        }
      }
      return;
    }
    const heights = [2.0, 5.0, 3.0, 6.0, 2.5];
    for (var i = 0; i < heights.length; i++) {
      final x = (2.5 + i * 2.75) * u;
      canvas.drawLine(Offset(x, (8 - heights[i]) * u),
          Offset(x, (8 + heights[i]) * u), paint);
    }
  }

  @override
  bool shouldRepaint(LaneGlyphPainter old) =>
      old.spectral != spectral || old.colour != colour;
}

class AudioTrackHeaderRow extends StatelessWidget {
  const AudioTrackHeaderRow({super.key});

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    Widget kicker(String text) => Align(
          alignment: Alignment.centerLeft,
          child: Text(t.kickerCase(text),
              style: t.kicker, maxLines: 1, overflow: TextOverflow.ellipsis),
        );
    return Container(
      key: const ValueKey<String>('atl-column-header'),
      height: t.density.timelineHeaderRow,
      color: t.surface1,
      padding:
          const EdgeInsets.only(left: outlineGap, right: outlineRowTrailing),
      child: Row(
        children: [
          const SizedBox(
              width: switchCellWidth * 3 + automationChipWidth + outlineGap + 16),
          const SizedBox(width: identityGap),
          SizedBox(width: numberCellWidth, child: kicker(l10n.columnNumber)),
          const SizedBox(width: identityGap + 6 + identityGap),
          Expanded(child: kicker(l10n.columnTrack)),
        ],
      ),
    );
  }
}

class AudioRowGround extends StatefulWidget {
  final bool selected;

  final Widget Function(bool over) builder;

  const AudioRowGround(
      {super.key, required this.selected, required this.builder});

  @override
  State<AudioRowGround> createState() => _AudioRowGroundState();
}

class _AudioRowGroundState extends State<AudioRowGround> {
  bool _over = false;

  @override
  Widget build(BuildContext context) {
    final scope = ThemeScope.of(context);
    final t = scope.theme;
    final motion = scope.motion;
    final spec = widget.selected
        ? motion.mark
        : _over
            ? motion.hoverIn
            : motion.hoverOut;
    return MouseRegion(
      onEnter: (_) => setState(() => _over = true),
      onExit: (_) => setState(() => _over = false),
      child: AnimatedContainer(
        duration: spec.duration,
        curve: spec.curve,
        decoration: BoxDecoration(
          color: widget.selected
              ? rowSelectionFill(t)
              : hoverTint(t, _over ? 0.5 : 0),
          borderRadius: t.shape == ThemeShape.lantern
              ? BorderRadius.circular(t.tokens.controlRadius)
              : null,
        ),
        child: widget.builder(_over),
      ),
    );
  }
}

/// Where a track's wave is read from: the source's own clock at canvas x 0,
/// and how fast it runs. Canvas x 0 is the axis's left padding, comp time 0
/// sits a padding's width in, and the source's own clock runs from there
/// less wherever the layer starts it.
(double, double) audioWaveClock(
    AudioTrackRow track, TimelineAxis axis, double fps) {
  final startOffset = rationalSeconds(track.entry.info.span.startOffset);
  final secondsPerPixel =
      axis.perFrame <= 0 || fps <= 0 ? 0.0 : 1 / (axis.perFrame * fps);
  return (-startOffset - TimelineAxis.pad * secondsPerPixel, secondsPerPixel);
}

/// A track's level as a readout, or null while it is keyed. Unity says
/// nothing, so it is left off the lane.
String? audioLevelReading(BridgeScalar scalar) => switch (scalar) {
      BridgeScalar_Static(:final field0) when field0.abs() < 0.05 => null,
      BridgeScalar_Static(:final field0) => field0 <= volumeBandFloorDb
          ? l10n.volumeNegInf
          : '${field0.toStringAsFixed(1)} dB',
      _ => null,
    };
