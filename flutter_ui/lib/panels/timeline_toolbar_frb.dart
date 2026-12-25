
import 'package:flutter/foundation.dart';
import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/beats.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:provider/provider.dart';
import '../icons/icons.dart';
import '../icons/lumit_icon.dart' as glyph;
import '../icons/lumit_icons.dart';
import '../l10n/strings.dart';
import '../state/beats_notice.dart';
import '../state/comp_model.dart';
import '../state/settings.dart';
import '../state/timecode.dart';
import '../state/timeline_columns.dart';
import '../theme/theme.dart';
import '../widgets/controls.dart';
import '../shell/menu_bar_frb.dart'
    show newLayerFrb, newLayerRow, pasteSelectionFrb;
import '../widgets/time_readout.dart';
import 'graph_channels.dart';
import 'graph_maths.dart';
import 'insert_footage.dart' show insertFootage;
import 'layer_fold_frb.dart' show RevealFilter;
import 'timeline_extras_frb.dart';
import 'timeline_metrics_frb.dart';

/// **A control standing in one of the Timeline's two chrome rows**, grown to
/// the height the density states for them.
///
/// In plain terms: Regular's chrome rows are taller than they used to be, so
/// the tabs, the search well and the two readouts in them are told to stand
/// 20 tall instead of each measuring itself to something between 13 and 16 and
/// floating in a band of ground. Compact states no height at all — its rows
/// are the rows these controls were built for — and this hands the control
/// straight back, so nothing about Compact changed by a pixel.
///
/// A `HouseButton` handed a height centres its label in it; a well handed one
/// takes it in place of its own, because a tight constraint from above wins
/// over a box's own preferred size.
Widget timelineChromeControl(LumitTheme t, Widget child) {
  final height = t.density.timelineChromeControl;
  return height == null ? child : SizedBox(height: height, child: child);
}

class TimelinePlaybackRate extends StatelessWidget {
  const TimelinePlaybackRate({super.key});

  @override
  Widget build(BuildContext context) {
    final ui = Provider.of<LumitUiState>(context, listen: false);
    return ValueListenableBuilder<(int, int)>(
      valueListenable: ui.playbackRate,
      builder: (context, rate, _) {
        final (speed, slow) = rate;
        if (speed == 0) return const SizedBox.shrink();
        final t = ThemeScope.of(context).theme;
        final amount = slow == 1
            ? '${speed.abs()}'
            : speed.abs() == 1
                ? '1/$slow'
                : '${speed.abs() / slow}';
        return Padding(
          padding: const EdgeInsetsDirectional.only(start: 8),
          child: Text(
            l10n.timelinePlaybackRate(speed < 0 ? '−$amount' : amount),
            key: const ValueKey('timeline-playback-rate'),
            textDirection: TextDirection.ltr,
            style: t.mono.copyWith(fontSize: 11, color: t.textPrimary),
          ),
        );
      },
    );
  }
}

/// The outline's toolbar (docs/07 §4.1, §12A.1): the timecode and frame
/// readouts at the far left, the layer search stretched across the middle as
/// an inset well, and the Layers / Graph mode segments at the far right — with
/// the master motion-blur and shy-filter buttons and the ⋯ menu (the
/// layer/work-area/marker commands the old full-width toolbar carried) between
/// the well and the segments.
///
/// **The Timeline's first chrome row**, and so `t.density.timelineChromeRow` —
/// **24** under Regular, 18 under Compact (docs/15 §12A.6) — **plus the
/// navigator's band** (the owner's ruling): the time navigator
/// stands over the lane area alone, and this row grows by exactly its band to
/// meet the panel top, where the strip's blank half used to leave a sliver of
/// dead ground above it. The row used to be a plain secondary row at 19 either
/// way; the owner's ruling after desktop testing is that this row is aimed at
/// all day and 19 was too small to hit comfortably. It plus the header row
/// under it face exactly what the lane side spends on the strip and its ruler,
/// which is what makes the two halves meet.
///
/// **This is where the hit floor gives way** (§7.2): the buttons in
/// this row are the row's own height, well under the 32 nothing interactive is
/// supposed to hit-test below. They are not given the floor by slop, because
/// there is nowhere to take it from — a few pixels above is the composition
/// tab strip and a few below is the column header's own drag-to-reorder and
/// resize seams, so an expanded target here would swallow a neighbour's
/// gesture rather than add one. Across, where a row like this is actually
/// aimed, they keep their room. What an earlier change could do — and did — is
/// give the row itself more height and grow every control in it to match,
/// which is what [timelineChromeControl] is.
class Toolbar extends StatelessWidget {
  /// The read model, for the exact rate — no bridge calls in a build.
  final CompModel model;

  /// Listened to, not read: only the two readouts redraw as it moves.
  final ValueListenable<int> playhead;

  /// Where a typed time goes — the same take-hold-of-the-playhead move a drag
  /// on the ruler makes, so typing a time also stops the transport.
  final ValueChanged<int> onSeek;

  final TimelineMode mode;
  final ValueChanged<TimelineMode> onMode;
  final ValueChanged<String> onSearch;

  const Toolbar({
    super.key,
    required this.model,
    required this.playhead,
    required this.onSeek,
    required this.mode,
    required this.onMode,
    required this.onSearch,
  });

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    final (fpsNum, fpsDen) = model.fpsExact;
    final lastFrame = model.durationFrames - 1;
    // The clock and the frame count both read from the comp's Start
    // timecode, as in After Effects: a comp trimmed to start at 3 seconds
    // reads 00:00:03:00 and the frame there, on its first frame.
    final start = model.startFrame;
    return Container(
      key: const ValueKey('tl-toolbar'),
      height: t.density.timelineChromeRow + t.density.navigatorBand,
      color: t.m.panel,
      padding: const EdgeInsets.only(left: 10, right: 8, bottom: 1),
      child: Row(
        children: [
          ValueListenableBuilder<int>(
            valueListenable: playhead,
            builder: (context, frame, _) => Row(
              children: [
                timelineChromeControl(
                    t,
                    TimeReadout(
                      key: const ValueKey('tl-timecode'),
                      frame: frame,
                      format: (f) => timecodeOfRate(f + start, fpsNum, fpsDen),
                      widthChars: timecodeChars(fpsNum, fpsDen),
                      style:
                          t.mono.copyWith(fontSize: 11, color: t.textPrimary),
                      parse: (text) => switch (
                          framesOfTimecode(text, fpsNum, fpsDen)) {
                        final f? => f - start,
                        null => null,
                      },
                      onCommit: onSeek,
                      minFrame: 0,
                      maxFrame: 0x7fffffff,
                      tooltip: l10n.tipPlayheadTime,
                      // A **well**, because the clock can be typed into:
                      // the recess is what says so, and a time you can read is a
                      // time you should be able to state. It was bare text that
                      // happened to answer a click.
                      well: true,
                    )),
                const SizedBox(width: 4),
                timelineChromeControl(
                    t,
                    TimeReadout(
                      key: const ValueKey('tl-frame'),
                      frame: frame,
                      format: (f) => '${f + start}',
                      widthChars:
                          '${lastFrame < 0 ? start : lastFrame + start}'.length,
                      style:
                          t.mono.copyWith(fontSize: 10, color: t.textPrimary),
                      parse: (text) => switch (_frameOfTyped(text)) {
                        final f? => f - start,
                        null => null,
                      },
                      onCommit: onSeek,
                      minFrame: 0,
                      maxFrame: 0x7fffffff,
                      tooltip: l10n.tipFrameNumber,
                      editFormat: (f) => '${f + start}',
                    )),
              ],
            ),
          ),
          // How many frames there are in all, after the frame the playhead is
          // on: `F48 /250`, as the owner reads it after desktop testing. The
          // mockup writes a space after the slash; on a real comp the phrase
          // then breaks into three marks — a number, a lone stroke, another
          // number — where it is one reading: *of* 250. The slash binds to the
          // count it introduces, and the space before it is what separates the
          // phrase from the frame counter. One muted colour throughout, so the
          // count matches the counter rather than fading a step further.
          // Outside the listener, because a comp's length does not move as the
          // playhead does; outside the well, because the comp's length is not
          // editable and a recess round it would say it was.
          Text(
            ' / ${model.durationFrames}',
            style: t.mono.copyWith(fontSize: 10, color: t.textMuted),
          ),
          const TimelinePlaybackRate(),
          // The search well, stretched between the frame counter and the mode
          // tabs (§12A.1) — with the outline's own [outlineGap] of air at each
          // side (owner, desktop testing). It had the chrome row's 2, which is
          // the gap between two chips of one run; a well is not a chip in a
          // run, and at 2 it read as being wedged between the counter and the
          // tabs. The 8 is the rhythm the compose boxes keep from one another
          // in the rows below, so the panel breathes the same everywhere.
          const SizedBox(width: outlineGap),
          // A search box, not a bar: it keeps to a field's width and leaves
          // the rest of the row empty, so it reads as the box it is.
          Expanded(
            child: Align(
              alignment: Alignment.centerLeft,
              child: ConstrainedBox(
                constraints: const BoxConstraints(maxWidth: 220),
                // A field shows its menu without claiming the press, so this
                // claims it from the row's menu round it.
                child: GestureDetector(
                  onSecondaryTapUp: (_) {},
                  child: timelineChromeControl(
                      t, LayerSearchFrb(onChanged: onSearch, width: 1e9)),
                ),
              ),
            ),
          ),
          const SizedBox(width: outlineGap),
          // The two modes, at the far right of the row (§12A.1).
          // Kicker segments rather than icons: "Layers" and "Graph" are the
          // names of two shapes of the same panel, and a word says which one
          // is in force where two small glyphs made the reader guess.
          // Lantern draws the pair on the header line instead.
          if (t.shape != ThemeShape.lantern)
            modeTabs(context, mode, onMode),
        ],
      ),
    );
  }

  /// One of the three mode segments. The one in force wears the secondary
  /// button's outline and a `kickerOn` label; the others are frameless and
  /// muted. **No accent**: §3.1's accent list is closed, and a mode segment is
  /// not on it — which of the three is in force reads from the frame.
  static Widget modeTabs(BuildContext context, TimelineMode mode,
          ValueChanged<TimelineMode> onMode) =>
      Segment(
        key: const ValueKey('tl-mode-tabs'),
        tall: ThemeScope.of(context).theme.density.timelineChromeControl ?? 16,
        children: [
          _modeTab(
            context,
            keyName: 'tl-view-lanes',
            label: l10n.timelineModeLayers,
            tip: l10n.tipLaneView,
            active: mode == TimelineMode.layers,
            onPressed: () => onMode(TimelineMode.layers),
          ),
          _modeTab(
            context,
            // Keeps the key the old Graph toolbar button had, so the
            // graph editor's own tests and muscle memory both still
            // find it.
            keyName: 'tl-graph',
            label: l10n.timelineModeGraph,
            tip: l10n.tipGraphView,
            active: mode == TimelineMode.graph,
            onPressed: () => onMode(TimelineMode.graph),
          ),
        ],
      );

  static Widget _modeTab(
    BuildContext context, {
    required String keyName,
    required String label,
    required String tip,
    required bool active,
    required VoidCallback onPressed,
  }) {
    final t = ThemeScope.of(context).theme;
    return LumitTooltip(
      message: tip,
      action: 'graph.toggle',
      child: SegmentOption(
        key: ValueKey<String>(keyName),
        active: active,
        onTap: onPressed,
        child: Text(t.kickerCase(label), style: active ? t.kickerOn : t.kicker),
      ),
    );
  }

  /// A typed frame number, with or without the `f` the readout wears. Null for
  /// anything that is not a number at all, which leaves the readout alone.
  static int? _frameOfTyped(String text) {
    var trimmed = text.trim().toLowerCase();
    if (trimmed.startsWith('f') || trimmed.startsWith('F')) {
      trimmed = trimmed.substring(1);
    }
    return int.tryParse(trimmed.trim());
  }
}

Widget _stripRule(LumitTheme t) => Padding(
      padding: const EdgeInsets.symmetric(horizontal: 6),
      child: Container(width: 1, height: 10, color: t.m.lineStrong),
    );

Widget _compToggleButton(
  BuildContext context, {
  required String keyName,
  required LumitIcon icon,
  required bool on,
  required String tip,
  required VoidCallback onPressed,
}) {
  final t = ThemeScope.of(context).theme;
  return LumitTooltip(
    message: tip,
    child: HouseButton(
      key: ValueKey<String>(keyName),
      small: true,
      frameless: true,
      // No vertical padding: a 16px glyph plus the button's own 1px edge is
      // the whole of an 18px bottom bar, and 2px more spilled it.
      padding: const EdgeInsets.symmetric(horizontal: 4),
      onPressed: onPressed,
      child: lumitToggle(icon,
          on: on, size: iconSize, color: on ? t.textPrimary : t.textMuted),
    ),
  );
}

/// The commands that used to line the full-width toolbar, one menu deep:
/// adding layers, the razor, the work area, markers and beat detection.
///
/// It rides in the panel's bottom bar with the other comp-wide switches
/// (§12A.1); it was in the timecode row until the redesign, and every command
/// and key in it is the one it always was.
///
/// A right-click on empty lane ground opens it too, at [position], with
/// [frame] under the pointer as the "here" of the two work-area rows. The
/// razor row stays on the button: the ground has no razor to hand over.
/// The empty ground under the outline's rows opens it too, with no [frame],
/// so "here" is the playhead.
/// What Expand all and Collapse all run, null for a row with nothing to do,
/// and the reveals the Animation menu has.
typedef TimelineFoldRows = ({
  VoidCallback? expand,
  VoidCallback? collapse,
  ValueChanged<RevealFilter>? reveal,
  bool anyPicked,
});

List<Widget> timelineFoldRows(TimelineFoldRows fold, VoidCallback close) {
  Widget row(String id, String text, String? action, VoidCallback? run) =>
      MenuRow(
        key: ValueKey<String>('tl-$id'),
        enabled: run != null,
        onPressed: () {
          close();
          run?.call();
        },
        child: MenuLabel(text, action: action, enabled: run != null),
      );
  return [
    row('expand-all', l10n.expandAll, 'timeline.expand.all', fold.expand),
    row('collapse-all', l10n.collapseAll, 'timeline.collapse.all',
        fold.collapse),
    if (fold.reveal case final reveal?) ...[
      row('reveal-animated', l10n.menuRevealPropertiesWithKeyframes,
          'reveal.animated', () => reveal(RevealFilter.keyframed)),
      row('reveal-changed', l10n.menuRevealAllModifiedProperties,
          'reveal.changed', () => reveal(RevealFilter.modified)),
      row('reveal-picked', l10n.menuRevealSelectedProperties, null,
          fold.anyPicked ? () => reveal(RevealFilter.picked) : null),
    ],
  ];
}

Future<void> showTimelineMoreMenu(
  BuildContext context, {
  required CompositionReference comp,
  required ValueListenable<int> playhead,
  Offset? position,
  int? frame,
  bool razor = false,
  VoidCallback? onToggleRazor,
  required VoidCallback onChanged,
  TimelineFoldRows? fold,
}) async {
  final box = context.findRenderObject();
  if (box is! RenderBox) return;
  final playheadNow = playhead.value;
  final app = context.read<LumitState>();
  final ui = context.read<LumitUiState>();
  final picked = await showMenuAt<String>(
    context: context,
    // Anchored on the button. Opening from a *bottom* bar, the popup's own
    // layout pulls it back up on screen rather than running off below —
    // which is why the anchor no longer guesses at an offset.
    position: position ?? box.localToGlobal(Offset.zero),
    width: 240,
    rows: (close) => [
      SubmenuRow(
        key: const ValueKey('tl-add-layer'),
        closeParent: () => close(null),
        submenu: (dismiss) => FloatSurface(
          width: 240,
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              for (final (action, label) in _newLayerKinds())
                MenuRow(
                  key: ValueKey<String>('tl-new-$action'),
                  onPressed: () {
                    dismiss();
                    newLayerFrb(context, ui, comp, action);
                  },
                  child: MenuLabel(label, action: action),
                ),
              MenuRow(
                key: const ValueKey<String>('tl-insert-footage'),
                onPressed: () {
                  dismiss();
                  insertFootage(context, ui, comp,
                      frame: ui.playheadFrame.value,
                      cut: false,
                      row: newLayerRow(ui, comp));
                },
                child: MenuLabel(l10n.insertFootage),
              ),
            ],
          ),
        ),
        child: Text(l10n.newLayer),
      ),
      MenuRow(
          key: const ValueKey('tl-paste'),
          onPressed: () => close('paste'),
          child: MenuLabel(l10n.menuPaste, action: 'edit.paste')),
      MenuRow(
          key: const ValueKey('tl-select-all'),
          onPressed: () => close('select-all'),
          child: MenuLabel(l10n.menuSelectAll, action: 'edit.select.all')),
      MenuRow(
          key: const ValueKey('tl-deselect-all'),
          enabled: ui.selectedLayerIds.isNotEmpty,
          onPressed: () => close('deselect-all'),
          child: MenuLabel(l10n.menuDeselectAll,
              action: 'edit.deselect.all',
              enabled: ui.selectedLayerIds.isNotEmpty)),
      const MenuDivider(),
      if (fold != null) ...[
        ...timelineFoldRows(fold, () => close(null)),
        const MenuDivider(),
      ],
      MenuRow(
          key: const ValueKey('tl-work-in'),
          onPressed: () => close('work-in'),
          child: Text(l10n.workAreaStart)),
      MenuRow(
          key: const ValueKey('tl-work-out'),
          onPressed: () => close('work-out'),
          child: Text(l10n.workAreaEnd)),
      MenuRow(
          key: const ValueKey('tl-clear-work-area'),
          enabled: comp.getWorkArea() != null,
          onPressed: () => close('work-clear'),
          child: Text(l10n.workAreaClear)),
      const MenuDivider(),
      MenuRow(
          key: const ValueKey('tl-markers'),
          onPressed: () => close('markers'),
          child: Text(l10n.menuCompMarkers)),
      MenuRow(
          key: const ValueKey('tl-detect-beats'),
          onPressed: () => close('beats'),
          child: Text(l10n.menuDetectBeats)),
      if (onToggleRazor != null) ...[
        const MenuDivider(),
        MenuRow(
            key: const ValueKey('tl-razor'),
            onPressed: () => close('razor'),
            child: MenuLabel(razor ? l10n.disarmRazor : l10n.armRazor,
                action: 'tool.razor')),
      ],
    ],
  );
  if (!context.mounted) return;
  switch (picked) {
    case 'paste':
      pasteSelectionFrb(app, ui, comp, ui.selectedLayer.value);
    case 'select-all':
      ui.setSelection(comp.getLayers());
    case 'deselect-all':
      ui.clearSelection();
    case 'razor':
      onToggleRazor?.call();
    case 'work-in' || 'work-out':
      comp.setWorkArea(
        span: workAreaWith(
          comp: comp,
          current: comp.getWorkArea(),
          wanted: (frame ?? playheadNow) + (picked == 'work-in' ? 0 : 1),
          isStart: picked == 'work-in',
        ),
      );
      onChanged();
    case 'work-clear':
      comp.setWorkArea(span: null);
      onChanged();
    case 'markers':
      await showMarkerEditorFrb(
        context: context,
        comp: comp,
        playheadFrame: playheadNow,
      );
      onChanged();
    case 'beats':
      // Seconds-long on a long comp, so it runs off-thread and the markers
      // appear when it finishes. The card is up for those seconds so the
      // silence is not mistaken for a command that did not land, and it comes
      // down either way — and a comp with nothing sounding in it now says so
      // on the status line rather than by leaving the Timeline unchanged.
      runBeatDetection(
        app: context.read<LumitState>(),
        comp: comp,
        options: BridgeBeatOptions.standard(),
        onFound: (_) => onChanged(),
      );
    case _:
      return;
  }
}

List<(String, String)> _newLayerKinds() => [
      ('layer.new.solid', l10n.menuSolidEllipsis),
      ('layer.new.text', l10n.menuText),
      ('layer.new.camera', l10n.menuCamera),
      ('layer.new.light.point', l10n.menuLight),
      ('layer.new.particles', l10n.menuParticles),
      ('layer.new.smoke', l10n.menuSmoke),
      ('layer.new.cloud', l10n.menuCloud),
      ('layer.new.adjustment', l10n.menuAdjustment),
      ('layer.new.null', l10n.menuNull),
      ('layer.new.group', l10n.groupDefaultName),
      ('layer.new.sequence', l10n.cutInsertVideoTrack),
      ('layer.new.bus', l10n.menuBus),
    ];

/// A key command drawn as a glyph of the set, its word the tooltip and the
/// semantic label, folded with the gap before it into a [FoldItem].
FoldItem _keyCommand(
  BuildContext context,
  LumitTheme t,
  String keyName,
  String mark,
  String word, {
  required void Function(BuildContext buttonContext) onPressed,
  String? tip,
  String? action,
  bool on = false,
  double gap = 2,
}) =>
    FoldItem(
      label: word,
      selected: on,
      icon: glyph.LumitIcon(mark, size: iconSize, colour: t.textSecondary),
      onPressed: () => onPressed(context),
      child: Padding(
        padding: EdgeInsets.only(left: gap),
        child: LumitTooltip(
          message: tip ?? word,
          action: action,
          child: Builder(
            builder: (buttonContext) => HouseButton(
              key: ValueKey<String>(keyName),
              small: true,
              frameless: true,
              active: on,
              padding: const EdgeInsets.symmetric(horizontal: 4),
              onPressed: () => onPressed(buttonContext),
              child: ToggleGlyph(mark,
                  size: iconSize,
                  colour: on ? t.textPrimary : t.textMuted,
                  semanticLabel: word),
            ),
          ),
        ),
      ),
    );

/// **The key commands, at the outline's foot**, in Layers: the four
/// interpolations, acting on the key selection made in the outline above.
/// Graph view carries its own set on the graph's bar, [graphKeyCommands].
class KeyCommandStrip extends StatelessWidget {
  final ValueChanged<BridgeSideInterp>? onInterp;

  final ValueChanged<BuildContext>? onEaseBlock;

  const KeyCommandStrip({super.key, this.onInterp, this.onEaseBlock});

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    return Container(
      key: const ValueKey('tl-key-commands'),
      height: t.density.secondaryRow,
      color: t.m.panel,
      foregroundDecoration: BoxDecoration(
        border: Border(
            top: BorderSide(color: t.m.timeline.seam, width: t.m.edge)),
      ),
      padding: const EdgeInsets.only(left: 10),
      child: Align(
        alignment: Alignment.centerLeft,
        widthFactor: 1,
        child: FoldingRow(
          markKey: const ValueKey('tl-key-commands-overflow'),
          markWidth: iconSize + 8,
          markHeight: t.density.secondaryRow - 2,
          items: [
            _keyCommand(context, t, 'keys-interp-linear', LumitIcons.linear,
                l10n.easeLinear,
                gap: 0,
                onPressed: (_) =>
                    onInterp?.call(const BridgeSideInterp.linear())),
            _keyCommand(context, t, 'keys-interp-bezier', LumitIcons.easeInOut,
                l10n.easeEasy,
                action: 'graph.ease',
                onPressed: (_) => onInterp?.call(easyEase)),
            _keyCommand(
                context, t, 'keys-interp-hold', LumitIcons.hold, l10n.easeHold,
                onPressed: (_) =>
                    onInterp?.call(const BridgeSideInterp.hold())),
            _keyCommand(
                context, t, 'keys-interp-ease', LumitIcons.ease, l10n.keysEase,
                onPressed: (at) => onEaseBlock?.call(at)),
          ],
        ),
      ),
    );
  }
}

/// The graph's own key commands (docs/07 §5.3), on the graph's bar beside the
/// curves they shape: the eases, the tangent modes and Break handles. Runs are
/// 12 apart, buttons within a run 2. Unlit, as a selection spanning two modes
/// has no one answer to light; Break handles is a switch and lights.
///
/// Easing… is value lens only: a shape stamped while the speed lens is up
/// would land on the value graph, out of sight.
List<FoldItem> graphKeyCommands(
  BuildContext context,
  LumitTheme t, {
  required GraphLens lens,
  required bool breakHandles,
  required VoidCallback onToggleBreakHandles,
  required ValueChanged<BridgeSideInterp> onInterp,
  required ValueChanged<TangentMode> onTangentMode,
  required ValueChanged<BuildContext> onOpenEasing,
}) =>
    [
      _keyCommand(context, t, 'graph-interp-linear', LumitIcons.linear,
          l10n.easeLinear,
          tip: l10n.tipLinearKeyframes,
          gap: 12,
          onPressed: (_) => onInterp(const BridgeSideInterp.linear())),
      _keyCommand(context, t, 'graph-interp-bezier', LumitIcons.easeInOut,
          l10n.easeEasy,
          tip: l10n.tipEasyEase,
          action: 'graph.ease',
          onPressed: (_) => onInterp(easyEase)),
      _keyCommand(
          context, t, 'graph-interp-hold', LumitIcons.hold, l10n.easeHold,
          tip: l10n.tipHoldKeyframes,
          onPressed: (_) => onInterp(const BridgeSideInterp.hold())),
      if (lens == GraphLens.value)
        _keyCommand(context, t, 'graph-interp-easing', LumitIcons.bezier,
            l10n.easeCustom,
            tip: l10n.tipEasingEditor, onPressed: onOpenEasing),
      _keyCommand(
          context, t, 'graph-tangent-auto', LumitIcons.auto,
          l10n.graphTangentAuto,
          tip: l10n.tipTangentAuto,
          gap: 12,
          onPressed: (_) => onTangentMode(TangentMode.auto)),
      _keyCommand(
          context, t, 'graph-tangent-clamp', LumitIcons.clamp,
          l10n.graphTangentClamp,
          tip: l10n.tipTangentClamp,
          onPressed: (_) => onTangentMode(TangentMode.clamp)),
      _keyCommand(
          context, t, 'graph-tangent-free', LumitIcons.free,
          l10n.graphTangentFree,
          tip: l10n.tipTangentFree,
          onPressed: (_) => onTangentMode(TangentMode.free)),
      _keyCommand(
          context,
          t,
          'graph-break-handles',
          breakHandles ? LumitIcons.unlink : LumitIcons.link,
          l10n.graphBreakHandles,
          tip: breakHandles ? l10n.tipBreakHandlesOn : l10n.tipBreakHandlesOff,
          gap: 12,
          on: breakHandles,
          onPressed: (_) => onToggleBreakHandles()),
    ];

/// The outline's end of the bottom bar (§12A.1): one kicker per
/// column group, lit while that group is drawn.
///
/// Kickers rather than buttons because these name *containers* (§7.1) — they
/// are the same words the column headers carry, and clicking one takes its
/// columns away so the outline pares down to names and bars. Nothing here
/// touches the document: it is what this panel shows, and it lives as long as
/// the session does.
class ColumnToggles extends StatelessWidget {
  final List<TimelineGroup> groups;
  final Set<TimelineGroup> hidden;
  final ValueChanged<TimelineGroup> onToggle;

  /// What the chrome says, read once by the panel and handed down.
  /// These three toggles are the setting's **first consumer**: in every mode
  /// but [ChromeLabels.words] they draw the set's own Modes, Matte and
  /// Parent glyphs, and the word arrives in the tooltip as it does everywhere.
  final ChromeLabels labels;

  /// The Animated filter, which belongs on this end of the bar because it is
  /// the same kind of statement as the toggles beside it: what the **outline**
  /// draws. Everything right of the strip's rule is the document's.
  final bool animatedOnly;
  final VoidCallback onToggleAnimated;

  const ColumnToggles({
    super.key,
    required this.groups,
    required this.hidden,
    required this.onToggle,
    required this.labels,
    required this.animatedOnly,
    required this.onToggleAnimated,
    required this.comp,
    required this.model,
    required this.playhead,
    required this.razor,
    required this.onToggleRazor,
    required this.hideShy,
    required this.onToggleHideShy,
    required this.onChanged,
  });

  /// What the comp-wide switches act on, and the read model they read their
  /// state from (no bridge call in a build).
  final CompositionReference comp;
  final CompModel model;

  /// Read when a command in the ⋯ menu is picked, never per rebuild.
  final ValueListenable<int> playhead;
  final bool razor;
  final VoidCallback onToggleRazor;
  final bool hideShy;
  final VoidCallback onToggleHideShy;
  final VoidCallback onChanged;

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    final mbOn = model.motionBlurEnabled;
    final timings =
        Provider.of<LumitUiState>(context, listen: false).renderTimings;
    return Container(
      height: t.density.secondaryRow,
      color: t.m.panel,
      foregroundDecoration: BoxDecoration(
        border: Border(
            top: BorderSide(color: t.m.timeline.seam, width: t.m.edge)),
      ),
      padding: const EdgeInsets.only(right: 10),
      child: SingleChildScrollView(
        scrollDirection: Axis.horizontal,
        child: Row(
          children: [
            _stripRule(t),
            for (final group in groups) ...[
              LumitTooltip(
                message: l10n.tipToggleColumns(columnGroupLabel(group)),
                child: HouseButton(
                  key: ValueKey<String>('tl-column-${group.name}'),
                  small: true,
                  frameless: true,
                  padding: const EdgeInsets.symmetric(horizontal: 4),
                  onPressed: () => onToggle(group),
                  child: labels == ChromeLabels.words
                      ? Text(
                          t.kickerCase(columnGroupLabel(group)),
                          style: hidden.contains(group) ? t.kicker : t.kickerOn,
                        )
                      : ToggleGlyph(
                          _columnGlyph(group),
                          on: !hidden.contains(group),
                          size: iconSize,
                          colour: hidden.contains(group)
                              ? t.textMuted
                              : t.textPrimary,
                          semanticLabel: columnGroupLabel(group),
                        ),
                ),
              ),
              const SizedBox(width: 4),
            ],
            ListenableBuilder(
              listenable: timings,
              builder: (context, _) => LumitTooltip(
                message: l10n.tipToggleColumns(l10n.tipRenderTime),
                child: HouseButton(
                  key: const ValueKey('tl-column-timings'),
                  small: true,
                  frameless: true,
                  padding: const EdgeInsets.symmetric(horizontal: 4),
                  onPressed: () => timings.setMeasuring(!timings.measuring),
                  child: labels == ChromeLabels.words
                      ? Text(t.kickerCase(l10n.timeColumn),
                          style: timings.measuring ? t.kickerOn : t.kicker)
                      : ToggleGlyph(
                          LumitIcons.renderTime,
                          on: timings.measuring,
                          size: iconSize,
                          colour:
                              timings.measuring ? t.textPrimary : t.textMuted,
                          semanticLabel: l10n.tipRenderTime,
                        ),
                ),
              ),
            ),
            const SizedBox(width: 4),
            // The Animated filter, last of the outline's own marks (6.43). One
            // toggle rather than the withdrawn Keys sheet's *Show — All /
            // Animated* pair: two states are two states, and a word that reads
            // like its neighbours on a strip of them says which is in force
            // without spending a row on saying so twice.
            LumitTooltip(
              message:
                  animatedOnly ? l10n.tipAnimatedShowing : l10n.tipAnimatedOnly,
              child: HouseButton(
                key: const ValueKey('tl-filter-animated'),
                small: true,
                frameless: true,
                padding: const EdgeInsets.symmetric(horizontal: 4),
                onPressed: onToggleAnimated,
                child: labels == ChromeLabels.words
                    ? Text(t.kickerCase(l10n.filterAnimated),
                        style: animatedOnly ? t.kickerOn : t.kicker)
                    : ToggleGlyph(
                        LumitIcons.animated,
                        on: animatedOnly,
                        size: iconSize,
                        colour: animatedOnly ? t.textPrimary : t.textMuted,
                        semanticLabel: l10n.filterAnimated,
                      ),
              ),
            ),
            // **The two groups read apart** (§12A.1): everything left of this
            // rule says which *columns* the outline draws; everything right of
            // it is comp-wide — shy, master motion blur, and the overflow of
            // commands. They shared the timecode row until the redesign, where
            // a column toggle and a document switch sat shoulder to shoulder
            // with nothing to say they were different kinds of thing.
            _stripRule(t),
            _compToggleButton(
              context,
              keyName: 'tl-hide-shy',
              icon: LumitIcon.shyHidden,
              on: hideShy,
              tip: hideShy ? l10n.tipShyHidden : l10n.tipHideShy,
              onPressed: onToggleHideShy,
            ),
            _compToggleButton(
              context,
              keyName: 'tl-mb-master',
              icon: LumitIcon.motionBlur,
              on: mbOn,
              tip: mbOn
                  ? l10n.tipMasterMotionBlurOn
                  : l10n.tipMasterMotionBlurOff,
              onPressed: () {
                comp.setMotionBlurEnabled(on_: !mbOn);
                onChanged();
              },
            ),
            _stripRule(t),
            LumitTooltip(
              message: l10n.tipTimelineMore,
              child: Builder(
                builder: (menuContext) => HouseButton(
                  key: const ValueKey('tl-more'),
                  small: true,
                  frameless: true,
                  padding: const EdgeInsets.symmetric(horizontal: 4),
                  onPressed: () => showTimelineMoreMenu(
                    menuContext,
                    comp: comp,
                    playhead: playhead,
                    razor: razor,
                    onToggleRazor: onToggleRazor,
                    onChanged: onChanged,
                  ),
                  // The set's three dots. The character had no drawing in
                  // the interface's face and came out as an empty box.
                  child: glyph.LumitIcon(LumitIcons.more,
                      size: iconSize,
                      colour: t.textMuted,
                      semanticLabel: l10n.tipTimelineMore),
                ),
              ),
            ),
          ],
        ),
      ),
    );
  }
}

/// The set's own glyph for a column group — the one the drawing gives
/// that word. Only the three toggleable groups can be asked: the rest are
/// never drawn as a toggle.
String _columnGlyph(TimelineGroup group) => switch (group) {
      TimelineGroup.render => LumitIcons.modes,
      TimelineGroup.compose => LumitIcons.matte,
      TimelineGroup.parent => LumitIcons.parent,
      // Not toggleable, and so never asked; answered rather than thrown for,
      // because a glyph is not worth a crash.
      _ => LumitIcons.label,
    };
