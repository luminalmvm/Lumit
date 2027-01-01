import 'animation_lane_controls.dart';
import 'fx_section.dart' show FxRowHoverRegion;

import 'dart:math' as math;

import 'package:flutter/foundation.dart';
import 'package:flutter/gestures.dart' show kPrimaryMouseButton;
import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:provider/provider.dart';
import 'package:uuid/uuid.dart';
import '../icons/lumit_icon.dart' as glyph;
import '../icons/lumit_icons.dart';
import '../l10n/strings.dart';
import '../state/camera_rows.dart';
import '../state/drag_payloads.dart';
import '../state/timeline_columns.dart';
import '../theme/theme.dart';
import '../widgets/controls.dart';
import 'project_graph_drop.dart';
import '../widgets/row_marquee.dart' show NoRowMarquee;
import 'graph_editor_frb.dart';
import 'graph_maths.dart';
import 'clip_property_edit.dart';
import 'effect_param_row_frb.dart' show switchedOffRows;
import 'keyframe_controls_frb.dart' show RowPlayhead;
import 'layer_fold_frb.dart';
import 'timeline_timings.dart';
import 'timeline_metrics_frb.dart';
import 'timeline_layer_rows_frb.dart';
import 'timeline_bar_frb.dart';
import 'timeline_group_row_frb.dart';
import 'timeline_outline_row_frb.dart';
import 'package:lumit_flutter/state/group_clock.dart';

/// A scrollbar for a scroll view that is somewhere else in the tree.
///
/// `RawScrollbar` learns where its scrollable is from `ScrollNotification`s
/// rising through *its own* subtree. Sat in a gutter beside the scroll view,
/// it receives none — so it never repainted and the thumb was simply
/// invisible. This listens to the controller instead, which is the
/// thing it actually needs to know about, and drags it directly.
class GutterScrollbar extends StatefulWidget {
  final ScrollController controller;
  final Axis axis;
  const GutterScrollbar({
    super.key,
    required this.controller,
    this.axis = Axis.vertical,
  });

  @override
  State<GutterScrollbar> createState() => _GutterScrollbarState();
}

class _GutterScrollbarState extends State<GutterScrollbar>
    with TickerProviderStateMixin {
  late final HoverGlow _glow = HoverGlow(this, () => setState(() {}));

  @override
  void dispose() {
    _glow.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final scope = ThemeScope.of(context);
    final t = scope.theme;
    final motion = scope.motion;
    final controller = widget.controller;
    final axis = widget.axis;
    return AnimatedBuilder(
      animation: controller,
      builder: (context, _) {
        final position = positionOf(controller);
        if (position == null || !position.hasContentDimensions) {
          return const SizedBox.expand();
        }
        final viewport = position.viewportDimension;
        final range = position.maxScrollExtent;
        if (range <= 0.5 || viewport <= 0) return const SizedBox.expand();

        return LayoutBuilder(
          builder: (context, constraints) {
            final track = axis == Axis.vertical
                ? constraints.maxHeight
                : constraints.maxWidth;
            if (track <= 0) return const SizedBox.expand();
            final extent =
                (viewport / (viewport + range) * track).clamp(math.min(20.0, track), track).toDouble();
            final travel = track - extent;
            final reverse = axisDirectionIsReversed(position.axisDirection);
            final pixels = reverse ? range - position.pixels : position.pixels;
            final offset = travel <= 0 ? 0.0 : pixels / range * travel;

            void dragBy(double delta) {
              if (travel <= 0) return;
              controller.jumpTo(
                  (position.pixels + (reverse ? -delta : delta) / travel * range).clamp(0.0, range));
            }

            void hold(bool held) => _glow.mark(motion, held: held);
            final vertical = axis == Axis.vertical;
            final thumb = MouseRegion(
              cursor: SystemMouseCursors.grab,
              onEnter: (_) => _glow.mark(motion, over: true),
              onExit: (_) => _glow.mark(motion, over: false),
              child: GestureDetector(
                supportedDevices: dragDevices,
                key: const ValueKey('tl-gutter-thumb'),
                behavior: HitTestBehavior.opaque,
                onVerticalDragStart: vertical ? (_) => hold(true) : null,
                onVerticalDragUpdate:
                    vertical ? (d) => dragBy(d.delta.dy) : null,
                onVerticalDragEnd: vertical ? (_) => hold(false) : null,
                onVerticalDragCancel: vertical ? () => hold(false) : null,
                onHorizontalDragStart: vertical ? null : (_) => hold(true),
                onHorizontalDragUpdate:
                    vertical ? null : (d) => dragBy(d.delta.dx),
                onHorizontalDragEnd: vertical ? null : (_) => hold(false),
                onHorizontalDragCancel: vertical ? null : () => hold(false),
                child: Container(
                  // The 3 is along the thumb's length only: its thickness is
                  // set by the Positioned below, at the density's scrollbar
                  // in both directions.
                  margin: axis == Axis.horizontal
                      ? const EdgeInsets.symmetric(horizontal: 3)
                      : const EdgeInsets.symmetric(vertical: 3),
                  decoration: BoxDecoration(
                    // `surface_4`, the mockup's own thumb value: a raised
                    // block, not a rule. `hairline_strong` is for lines.
                    color:
                        scrollThumbColour(context, t, _glow.light, held: _glow.held),
                    borderRadius: BorderRadius.circular(ShapeTokens.stadium),
                  ),
                ),
              ),
            );

            // Swollen, the thumb is centred on whole pixels as it is at rest,
            // and on the way there its two edges move in step.
            final across = vertical ? constraints.maxWidth : constraints.maxHeight;
            final rest = DensityTokens.scrollbar;
            final swollen = _glow.swell(motion);
            final thickness = math.min(
                rest + scrollbarSwell * swollen, math.max(rest, across));
            final restInset = wholePixelInset(across, rest);
            final inset = restInset +
                (wholePixelInset(across, rest + scrollbarSwell)
                            .clamp(0.0, restInset) -
                        restInset) *
                    swollen;

            return Stack(
              children: [
                axis == Axis.vertical
                    ? Positioned(
                        top: offset,
                        // The same 7 the horizontal bar wears (§6.15), centred in
                        // the gutter. Floored, because the 12px gutter cannot
                        // centre a 7 on whole pixels and a block edge on a half
                        // pixel is a smear: half a pixel off centre is invisible,
                        // a soft edge is not.
                        left: inset,
                        width: thickness,
                        height: extent,
                        child: thumb)
                    : Positioned(
                        left: offset,
                        // The mockups' 7px bar (docs/15 §12A.6), centred in
                        // whatever bar carries it.
                        top: inset,
                        height: thickness,
                        width: extent,
                        child: thumb),
              ],
            );
          },
        );
      },
    );
  }
}

/// The seam between adjacent column groups, in a row: plain space of exactly
/// [groupDividerWidth]. The header's rule is enough to read the grouping by;
/// repeating it down every row of a tall stack is noise. The width matches
/// the header's seam so the two stay column-aligned.
const Widget rowSeam = SizedBox(width: groupDividerWidth);

TextStyle columnHeadingStyle(LumitTheme t) =>
    t.kicker.copyWith(fontWeight: FontWeight.w400);

/// The header's seam: the hairline that names the grouping, and the handle
/// that resizes the group to its left (docs/07 §4.2). Everything else keeps
/// its width, so a drag here widens or narrows the whole outline.
class _GroupSeam extends StatefulWidget {
  final ValueChanged<double> onResize;

  /// How far the seam has moved, reported as it moves and once with null when
  /// the hand lets go (T4): the outline draws its rows at the live width, so
  /// the Layers column's names widen under the drag rather than on release,
  /// and a switch column's cells go away as the seam passes them.
  final ValueChanged<double?> onResizeLive;
  const _GroupSeam(
      {super.key, required this.onResize, required this.onResizeLive});

  @override
  State<_GroupSeam> createState() => _GroupSeamState();
}

/// **Staged, and committed once on release**: a pointer move that called back
/// into the panel would rebuild every outline row, every picker, every lane and
/// every bar for one hairline moving a pixel.
///
/// So the gesture holds its own total, publishes it for the outline half alone
/// to draw at (T4's live width — clamped and snapped, so the seam stands where
/// the release will land it), and the panel's stored width hears about it
/// once, when the hand lets go. That is the rule every other drag in this
/// panel already follows: a bar stages in [BarDragPreview], a key in
/// `_KeyLaneState`, a work-area edge in the ruler's own `_dragFrame`.
class _GroupSeamState extends State<_GroupSeam> {
  double? _staged;

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    final staged = _staged;
    final rule = HoverMark(
      cursor: SystemMouseCursors.resizeColumn,
      builder: (context, lit) => SizedBox(
        width: groupDividerWidth,
        height: t.density.timelineHeaderRow,
        child: Center(
          child: Container(
            width: 1,
            height: 14,
            color: t.m.lineStrong.withValues(
                alpha: t.m.lineStrong.a * (staged == null ? lit : 1)),
          ),
        ),
      ),
    );
    return MouseRegion(
      cursor: SystemMouseCursors.resizeColumn,
      child: GestureDetector(
        supportedDevices: dragDevices,
        behavior: HitTestBehavior.opaque,
        onHorizontalDragStart: (_) => setState(() => _staged = 0),
        onHorizontalDragUpdate: (d) {
          setState(() => _staged = (_staged ?? 0) + d.delta.dx);
          widget.onResizeLive(_staged);
        },
        onHorizontalDragEnd: (_) {
          final moved = _staged;
          setState(() => _staged = null);
          if (moved != null && moved != 0) {
            widget.onResize(moved);
          } else {
            widget.onResizeLive(null);
          }
        },
        onHorizontalDragCancel: () {
          setState(() => _staged = null);
          widget.onResizeLive(null);
        },
        child: Stack(
          clipBehavior: Clip.none,
          children: [
            rule,
            // Where the seam will land, drawn only while the hand is on it.
            // `accent` because this *is* the one thing being aimed at, and it
            // is gone the moment the button lifts.
            //
            // **On the seam itself, not offset by the drag.** The live resize
            // (T4) already re-lays the header out at the width the release will
            // commit — clamped and snapped by [snapGroupWidth] — so this very
            // seam is standing where the drag will land it.
            if (staged != null)
              Positioned(
                left: groupDividerWidth / 2 - 0.5,
                top: 0,
                bottom: 0,
                child: IgnorePointer(
                  child: Container(
                    key: const ValueKey('tl-seam-preview'),
                    width: 1,
                    color: t.m.drop,
                  ),
                ),
              ),
          ],
        ),
      ),
    );
  }
}

/// The column-group header (docs/07 §4.2): **one kicker word per column**,
/// grouped into the clusters, each cluster draggable as a unit to reorder them.
///
/// Words, not icons (§12A.1). A column header names a container, and
/// §7.1 sets every container label as a kicker; a row of small glyphs made the
/// reader work out what each column *was* from the same marks the cells below
/// already carry. The switch cells still wear their icons — those are the
/// controls; this is the legend.
///
/// The second of the outline's two chrome rows, and so
/// `t.density.timelineHeaderRow` — **23** under Regular, 18 under Compact.
/// A shade shorter than the row above it, because that row is aimed
/// at and this one is mostly read.
class ColumnHeader extends StatelessWidget {
  final List<TimelineGroup> order;
  final Map<TimelineGroup, double> widths;

  /// Whether the compose group's width carries the matte mode toggles' room:
  /// the same answer the rows are given, so the MATTE and BLEND
  /// kickers stand over the cells below them either way.
  final bool matteToggles;
  final void Function(TimelineGroup dragged, TimelineGroup target) onReorder;

  final void Function(TimelineGroup group, double delta) onResize;

  /// The same drag as it happens, and null when it ends (T4) — what the
  /// outline draws its rows at while the hand is on the seam.
  final void Function(TimelineGroup group, double? delta) onResizeLive;

  final ValueChanged<Offset> onMenu;

  const ColumnHeader({
    super.key,
    required this.order,
    required this.widths,
    required this.matteToggles,
    required this.onReorder,
    required this.onResize,
    required this.onResizeLive,
    required this.onMenu,
  });

  @override
  Widget build(BuildContext context) {
    return GestureDetector(
      behavior: HitTestBehavior.opaque,
      onSecondaryTapUp: (d) => onMenu(d.globalPosition),
      child: _headings(context),
    );
  }

  Widget _headings(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    return Container(
      height: t.density.timelineHeaderRow,
      // The panel's own ground with a rule under it, like the timecode row
      // above — the mockup draws no raised strip here.
      color: t.m.panel,
      padding: const EdgeInsets.only(left: 10, right: 8, bottom: 1),
      child: Row(
        children: [
          for (var i = 0; i < order.length; i++) ...[
            // The seam resizes the group it follows, which is the one the eye
            // reads it as belonging to.
            if (i > 0)
              groupIsFixedWidth(order[i - 1])
                  ? rowSeam
                  : _GroupSeam(
                      key: ValueKey<String>('tl-seam-${order[i - 1].name}'),
                      onResize: (delta) => onResize(order[i - 1], delta),
                      onResizeLive: (delta) =>
                          onResizeLive(order[i - 1], delta),
                    ),
            _draggable(context, t, order[i]),
          ],
        ],
      ),
    );
  }

  Widget _draggable(BuildContext context, LumitTheme t, TimelineGroup group) {
    final content = SizedBox(
      width: widths[group],
      child: _cells(t, group, widths[group] ?? 0),
    );
    return DragTarget<TimelineGroup>(
      onWillAcceptWithDetails: (d) => d.data != group,
      onAcceptWithDetails: (d) => onReorder(d.data, group),
      builder: (context, candidate, _) => Draggable<TimelineGroup>(
        key: ValueKey<String>('tl-colgroup-${group.name}'),
        data: group,
        // **The tag rides the cursor.** Flutter's default anchors the feedback
        // to where the pointer was inside the *child* — and the child here is a
        // column header a couple of hundred pixels wide, while the tag is one
        // short word. Anchored at the pointer, the word is under the finger
        // wherever the header was taken hold of.
        dragAnchorStrategy: pointerDragAnchorStrategy,
        feedback: Container(
          height: t.density.timelineHeaderRow,
          padding: const EdgeInsets.symmetric(horizontal: 8),
          color: t.surface2,
          child: Center(
            child: Text(_labelOf(group), style: t.small),
          ),
        ),
        childWhenDragging: Opacity(opacity: 0.4, child: content),
        child: Container(
          color: candidate.isEmpty ? null : t.m.drop.withValues(alpha: 0.18),
          child: content,
        ),
      ),
    );
  }

  String _labelOf(TimelineGroup group) => columnGroupLabel(group);

  /// The header cells, in the same widths the rows use, so each word stands
  /// over its column. Indicators only — clicking a header does nothing; the
  /// switches live on the rows (docs/07 §4.2). Each carries a hover hint
  /// naming its column, which for a truncated word is how the whole of it is
  /// still read.
  Widget _cells(LumitTheme t, TimelineGroup group, double width) {
    Widget title(String text, String tip, double cellWidth,
            {double inset = 0}) =>
        SizedBox(
          width: cellWidth,
          child: LumitTooltip(
            message: tip,
            child: Align(
              alignment: Alignment.centerLeft,
              child: Padding(
                padding: EdgeInsets.only(left: inset),
                child: Text(t.kickerCase(text),
                    style: columnHeadingStyle(t),
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis),
              ),
            ),
          ),
        );
    return switch (group) {
      // One word over the whole cluster rather than five marks over five
      // cells: the switches themselves say which is which, down the rows.
      TimelineGroup.switches =>
        title(l10n.columnSwitches, l10n.columnSwitches, width),
      TimelineGroup.identity => Row(
          children: [
            // The twirl has no heading of its own, so the blank before the `#`
            // is the row's own twirl slot and gap.
            const SizedBox(width: 16 + identityGap),
            title(l10n.columnNumber, l10n.columnNumber, numberCellWidth),
            const SizedBox(width: identityGap),
            // **The dot column is headed by the set's Label glyph.** A word
            // here would be wider than the 16 the column is.
            //
            // Muted like every other kicker in this row, and centred, because
            // the dots it stands over are centred in their own cell.
            SizedBox(
              key: const ValueKey<String>('tl-colhead-label'),
              width: 16,
              child: LumitTooltip(
                message: l10n.tipLabelColour,
                child: Center(
                  child: glyph.LumitIcon(
                    LumitIcons.label,
                    size: 12,
                    colour: t.textMuted,
                    semanticLabel: l10n.tipLabelColour,
                  ),
                ),
              ),
            ),
            Expanded(
              child: Text(t.kickerCase(l10n.columnLayer),
                  style: columnHeadingStyle(t),
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis),
            ),
          ],
        ),
      TimelineGroup.render => title(l10n.columnModes, l10n.columnModes, width),
      TimelineGroup.timings => const TimingsHeaderCell(),
      TimelineGroup.compose => () {
          final (matte, blend) =
              composeCellWidths(width, matteToggles: matteToggles);
          // The compose titles carry the dropdown's own text inset, so each
          // sits directly over the text in the cell below it.
          return Row(
            children: [
              title(l10n.columnMatte, l10n.tipMatte, matte,
                  inset: dropdownTextInset),
              const SizedBox(width: cellGap),
              title(l10n.columnBlend, l10n.tipBlendMode, blend,
                  inset: dropdownTextInset),
            ],
          );
        }(),
      TimelineGroup.parent => title(l10n.columnParent, l10n.tipParent, width,
          inset: dropdownTextInset),
    };
  }
}

/// A number written the way the Timeline writes numbers: whole numbers plain, everything else
/// to two places — the drawing's own `960, 540`, `100`, `1.60`, `0.60`.
String keysNumberText(double v) =>
    v == v.roundToDouble() ? v.round().toString() : fixedText(v, 2);

/// The **Key readout row** (§3.3, `GraphMode.dc.html`): pinned at the foot of
/// Graph mode's outline while exactly one key is selected, reading
/// `KEY f<frame> <value><unit>` and offering that key's two influences as
/// editable wells.
///
/// **One key only**, because that is what it can say: two or more are a block,
/// and a block's readout is its own badge. It draws from the selection alone,
/// so it arrives and leaves with the key rather than being another thing to
/// dismiss (P1) — and it draws *nothing* when there is no single key, keeping
/// the outline's foot the height it was.
///
/// The wells commit through the same write the tangent handles make: a side
/// becomes a bezier at its current speed and the influence asked for, so
/// typing 33 into **In** and dragging the handle to a third of the span are
/// the same edit and one undo step.
class KeyReadoutRow extends StatelessWidget {
  final List<GraphChannel> channels;
  final Set<String> selectedKeys;
  final double fps;
  final VoidCallback onChanged;

  const KeyReadoutRow({
    super.key,
    required this.channels,
    required this.selectedKeys,
    required this.fps,
    required this.onChanged,
  });

  /// The one selected key, as its channel and its index — or null when the
  /// selection is not exactly one key that still exists.
  (GraphChannel, int)? get _one {
    if (selectedKeys.length != 1) return null;
    final id = selectedKeys.first;
    final hash = id.lastIndexOf('#');
    if (hash < 0) return null;
    final index = int.tryParse(id.substring(hash + 1));
    if (index == null) return null;
    final channelId = id.substring(0, hash);
    for (final channel in channels) {
      if (channel.id != channelId) continue;
      if (index < 0 || index >= channel.keys.length) return null;
      return (channel, index);
    }
    return null;
  }

  /// Write one side's influence, keeping the speed it already reads at — the
  /// tangent handle's own commit, reached by typing instead of by dragging.
  void _setInfluence(GraphChannel channel, int index, bool isOut, double v) {
    final keys = channel.keys;
    final side = sideWithInfluence(keys, index, isOut, v);
    commitChannelEdits({
      channel: BridgeScalar.keyframed([
        for (var i = 0; i < keys.length; i++)
          if (i == index)
            BridgeKeyframe(
              time: keys[i].time,
              value: keys[i].value,
              interpIn: isOut ? keys[i].interpIn : side,
              interpOut: isOut ? side : keys[i].interpOut,
            )
          else
            keys[i],
      ]),
    });
    onChanged();
  }

  Widget _well(String name, double percent, ValueChanged<num> set) => SizedBox(
        width: 40,
        child: DragValueField(
          key: ValueKey<String>(name),
          value: percent,
          min: 0,
          max: 1000,
          decimals: 0,
          onChanged: set,
        ),
      );

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    final one = _one;
    if (one == null) return const SizedBox.shrink();
    final (channel, index) = one;
    final key = channel.keys[index];
    final frame = laneKeyFrame(key, fps <= 0 ? 1 : fps, channel.on).round();
    final value = key.value;
    return Container(
      key: const ValueKey('tl-graph-key-readout'),
      height: t.density.secondaryRow,
      decoration: BoxDecoration(
        color: t.surface1,
        border: Border(top: BorderSide(color: t.hairline)),
      ),
      padding: const EdgeInsets.only(left: 10, right: 8),
      child: LayoutBuilder(
        builder: (context, box) => SingleChildScrollView(
          scrollDirection: Axis.horizontal,
          child: ConstrainedBox(
            constraints: BoxConstraints(minWidth: box.maxWidth),
            child: IntrinsicWidth(
              child: Row(
                children: [
                  Text(t.kickerCase(l10n.graphKeyKicker), style: t.kicker),
                  const SizedBox(width: 8),
                  Text(l10n.graphKeyFrame(frame),
                      style:
                          t.mono.copyWith(fontSize: 10, color: t.textPrimary)),
                  const SizedBox(width: 8),
                  Text(keysNumberText(value),
                      style:
                          t.mono.copyWith(fontSize: 10, color: t.textPrimary)),
                  if (graphChannelUnit(channel) case final String unit) ...[
                    const SizedBox(width: 3),
                    Text(unit,
                        style:
                            t.mono.copyWith(fontSize: 9, color: t.textMuted)),
                  ],
                  const Spacer(),
                  Text(t.kickerCase(l10n.graphEaseIn), style: t.kicker),
                  const SizedBox(width: 6),
                  _well(
                      'tl-graph-key-in',
                      (sideInfluence(key.interpIn) * 100).roundToDouble(),
                      (v) => _setInfluence(
                          channel, index, false, v.toDouble())),
                  const SizedBox(width: 3),
                  Text(l10n.unitSymbolPercent,
                      style: t.mono.copyWith(fontSize: 9, color: t.textMuted)),
                  const SizedBox(width: 8),
                  Text(t.kickerCase(l10n.graphEaseOut), style: t.kicker),
                  const SizedBox(width: 6),
                  _well(
                      'tl-graph-key-out',
                      (sideInfluence(key.interpOut) * 100).roundToDouble(),
                      (v) =>
                          _setInfluence(channel, index, true, v.toDouble())),
                  const SizedBox(width: 3),
                  Text(l10n.unitSymbolPercent,
                      style: t.mono.copyWith(fontSize: 9, color: t.textMuted)),
                ],
              ),
            ),
          ),
        ),
      ),
    );
  }
}

/// What the outline's rows draw a selection from, published by the panel
/// rather than handed down as three separate values.
///
/// **Why it is published.** Picking a property — or an effect, picked over in
/// the Effect controls panel — used to be a `setState` on the whole Timeline:
/// the toolbar, the column headers, every picker, every bar and every one of
/// the rows redrew so that one row could go from unlit to lit. Measured at 858
/// widgets for a single click on a two-layer project, and it grows with the
/// stack, which is what made selecting feel slow. The panel now sets this
/// instead, and each layer's block listens for its **own** slice of it, so a
/// click repaints the rows whose selectedness actually changed and nothing
/// else. Same rule as the playhead's (see `rebuild_budget_test`).
class TimelineSelection {
  const TimelineSelection({
    this.layers = const {},
    this.properties = const [],
    this.highlighted,
    this.colours = const {},
    this.others = const {},
  });

  /// The selected **layers**, as their ids in string form — the shell's list
  /// as the rows read it.
  ///
  /// It travels here rather than down the build as a set, because a row that
  /// takes its lit state as a build-time flag can only be lit by rebuilding the
  /// panel that hands it down.
  final Set<String> layers;

  /// The selected properties' fold paths, in selection order.
  final List<String> properties;

  /// The layer whose fold-out was last touched.
  final String? highlighted;

  /// Each selected path's graph line colours, for tinting its label.
  final Map<String, List<Color>> colours;

  /// What the other people in a shared project have selected: by layer id
  /// or property path, the colour of each person who has it selected. A
  /// layer is here too when it is a property or a keyframe on it they hold.
  final Map<String, List<int>> others;
}

/// One layer's share of [TimelineSelection] — everything its row and its fold
/// rows draw, and nothing another layer's selection can change.
class LayerSelection {
  const LayerSelection({
    required this.selected,
    required this.highlighted,
    required this.properties,
    required this.colours,
    this.others = const [],
    this.otherProperties = const {},
  });

  final bool selected;
  final bool highlighted;
  final List<String> properties;
  final Map<String, List<Color>> colours;

  final List<int> others;

  final Map<String, List<int>> otherProperties;

  static LayerSelection of(TimelineSelection all, String layerId,
      {bool Function(String)? ownsPath}) {
    bool owns(String path) => ownsPath?.call(path) ?? isUnderPath(layerId, path);
    final mine = [
      for (final path in all.properties)
        if (owns(path)) path,
    ];
    return LayerSelection(
      selected: all.layers.contains(layerId),
      // A layer marks itself when its fold was last touched, and when a
      // selected property is one of its own (docs/07 §4.3).
      highlighted: all.highlighted == layerId || mine.isNotEmpty,
      properties: mine,
      colours: {
        for (final path in mine)
          if (all.colours[path] case final line?) path: line,
      },
      others: all.others[layerId] ?? const [],
      otherProperties: {
        for (final held in all.others.entries)
          if (owns(held.key)) held.key: held.value,
      },
    );
  }

  /// Whether this row would draw itself exactly as [other] does. The colours
  /// are compared as well as the paths: a curve's colour is its place in the
  /// whole selection, so picking a row on one layer can re-colour another's.
  bool sameAs(LayerSelection other) {
    if (selected != other.selected) return false;
    if (highlighted != other.highlighted) return false;
    if (!listEquals(properties, other.properties)) return false;
    if (!listEquals(others, other.others)) return false;
    if (otherProperties.length != other.otherProperties.length) return false;
    for (final held in otherProperties.entries) {
      if (!listEquals(held.value, other.otherProperties[held.key])) {
        return false;
      }
    }
    if (colours.length != other.colours.length) return false;
    for (final entry in colours.entries) {
      if (!listEquals(entry.value, other.colours[entry.key])) return false;
    }
    return true;
  }
}

/// Rebuilds one layer's block only when that layer's own slice of the
/// selection changes.
///
/// Public because both halves of the table need it: the lane bar draws itself
/// lit from the same slice the outline row does, and a bar left taking its
/// `selected` as a build-time flag would put the panel-wide `setState` back for
/// the half that has the most widgets in it.
class LayerBlock extends StatefulWidget {
  const LayerBlock({
    this.graphLayer,
    super.key,
    required this.selection,
    required this.layerId,
    required this.builder,
    this.onlyLit = false,
    this.onEffectDropped,
    this.audioOnly = false,
    this.ownsPath,
  });

  final ValueListenable<TimelineSelection> selection;
  final String layerId;
  final bool Function(String)? ownsPath;
  final Widget Function(BuildContext context, LayerSelection mine) builder;

  /// An effect dragged from Effects & presets and let go on this layer, by
  /// the name `addEffect` takes. Both halves of the table take the drop, so
  /// the row and its bar are the same target.
  final LayerReference? graphLayer;
  final ValueChanged<EffectDragData>? onEffectDropped;
  final bool audioOnly;

  /// Watch the lit state alone, not the whole slice — what the lane half
  /// wants: a bar draws a layer's span and whether the layer is chosen, and a
  /// property picked *inside* the layer moves neither. Without it, picking a
  /// row redrew the bar beside it (`rebuild_budget_test` counts exactly that).
  final bool onlyLit;

  @override
  State<LayerBlock> createState() => _LayerBlockState();
}

class _LayerBlockState extends State<LayerBlock> {
  late LayerSelection _mine = _read();

  LayerSelection _read() =>
      LayerSelection.of(widget.selection.value, widget.layerId, ownsPath: widget.ownsPath);

  @override
  void initState() {
    super.initState();
    widget.selection.addListener(_follow);
  }

  @override
  void didUpdateWidget(covariant LayerBlock old) {
    super.didUpdateWidget(old);
    if (old.selection != widget.selection) {
      old.selection.removeListener(_follow);
      widget.selection.addListener(_follow);
    }
    // The panel is rebuilding for some other reason — a document edit, a
    // column resize — so this is the free moment to take the current slice
    // rather than hold one the notifier moved past.
    _mine = _read();
  }

  @override
  void dispose() {
    widget.selection.removeListener(_follow);
    super.dispose();
  }

  void _follow() {
    final next = _read();
    final same =
        widget.onlyLit ? next.selected == _mine.selected : next.sameAs(_mine);
    if (same) return;
    setState(() => _mine = next);
  }

  /// **The block paints on its own layer.** Rebuilding one block is cheap
  /// (0.1 ms measured), but the band behind it sits on a single repaint
  /// boundary, so one dirty row made the whole three-screenful picture
  /// re-record: 10–15 ms of the click frame with nothing else in it
  /// (docs/impl/ui-performance.md §4.3). With a layer per block the click
  /// re-records the two blocks whose light moved and the rest translate.
  @override
  Widget build(BuildContext context) {
    final block = RepaintBoundary(child: widget.builder(context, _mine));
    final dropped = widget.onEffectDropped;
    if (dropped == null) return block;
    final layer = widget.graphLayer;
    return DragTarget<EffectDragData>(
      onWillAcceptWithDetails: (d) => !widget.audioOnly || d.data.supportsAudio,
      onAcceptWithDetails: (details) => dropped(details.data),
      // Always there, lit or not: a box that came and went with the drag
      // would rebuild the row under the pointer from nothing.
      builder: (context, candidate, _) => DropZone(
        lit: candidate.isNotEmpty,
        weight: 1,
        wash: 0.06,
        child: layer == null ? block : ProjectGraphDrop(
          target: (layer: layer, clip: null), child: block),
      ),
    );
  }
}

class _CameraRow extends StatefulWidget {
  final LayerReference layer;
  final FoldEffectParamRow row;
  final Widget Function(CameraValues camera) builder;

  const _CameraRow(
      {required this.layer, required this.row, required this.builder});

  @override
  State<_CameraRow> createState() => _CameraRowState();
}

class _CameraRowState extends State<_CameraRow> {
  late CameraRows _camera;
  late (BridgeEffectValue?, bool, String?) _shown;

  (BridgeEffectValue?, bool, String?) _read() {
    final (:values, :off, :why) =
        switchedOffRows(widget.row.info, _camera.value);
    final id = widget.row.param.id;
    return (values[id], off.contains(id), why[id]);
  }

  void _listen() {
    _camera = context.read<LumitUiState>().cameraRows(widget.layer)
      ..addListener(_follow);
    _shown = _read();
  }

  @override
  void initState() {
    super.initState();
    _listen();
  }

  @override
  void didUpdateWidget(covariant _CameraRow old) {
    super.didUpdateWidget(old);
    final before = _camera;
    _listen();
    before.removeListener(_follow);
  }

  @override
  void dispose() {
    _camera.removeListener(_follow);
    super.dispose();
  }

  void _follow() {
    final next = _read();
    if (next != _shown) setState(() => _shown = next);
  }

  @override
  Widget build(BuildContext context) => widget.builder(_camera.value);
}

Widget _followingCamera(LayerReference layer, LayerFoldRow row,
        Widget Function(CameraValues camera) line) =>
    switch (effectRowOf(row)) {
      final own? when takesCamera(own.info) =>
        _CameraRow(layer: layer, row: own, builder: line),
      _ => line(const {}),
    };

Widget timelinePropertyRow({
  required LayerRow owner,
  Map<UuidValue, LayerReference>? clipLayers,
  required LayerFoldRow row,
  required CompositionReference comp,
  required ValueChanged<PointerDownEvent> onPointerDown,
  required ValueColumn valueColumn,
  required ValueColumn timingsColumn,
  required double baseIndent,
  double? eyeX,
  required List<int> others,
  required List<String> selected,
  required Map<String, List<Color>> colours,
  required ValueChanged<String> onSelectProperty,
  required ValueChanged<String> onEditProperty,
  required Set<int> Function(String) keysPickedOn,
  required int playheadFrame,
  required ValueChanged<int> onSeek,
  required ValueChanged<String> onToggle,
  required void Function(List<String>, bool)? onFoldPaths,
  required VoidCallback onChanged,
}) {
  Widget controls(LayerFoldRow row, int playheadFrame, {bool outside = false}) {
    final artwork = owner.artwork[row];
    final path = owner.pathOf(row);
    final layer = clipLayers?[owner.presentation[row]?.clip?.id] ??
        owner.entry.layer;
    final local = artwork?.placement.layerPath(path) ?? path;
    String programme(String key) =>
        artwork?.placement.propertyPath(key) ?? key;
    Widget decorate(Widget widget, CameraValues camera) {
      if (outside || owner.entry.info.switches.locked ||
          artwork?.info.switches.locked == true || animationAxes(row).isEmpty ||
          owner.shared.containsKey(row)) {
        return widget;
      }
      return withLaneButton(FxRowHoverRegion(child: widget), path, comp, onChanged,
          expanded: owner.laneGroups[row],
          axes: animationAxes(row),
          adds: switchedOffRow(row, camera) == null,
          setExpanded: (open) => onFoldPaths == null
              ? onToggle('$path/lane')
              : onFoldPaths(['$path/lane'], open));
    }
    Widget line(CameraValues camera) => Listener(
      onPointerDown: (event) {
        onPointerDown(event);
        if (event.buttons == kPrimaryMouseButton && artwork != null &&
            !artwork.ui.timelineClipIds.value.contains(artwork.target.clip.toString())) {
          artwork.ui.selectTimelineClip(
              artwork.target.layer, artwork.target.clip);
        }
      },
      child: decorate(FoldRow(
        key: ValueKey<String>('tl-keys-prop-$path'),
        comp: artwork?.source ?? onClock(comp, layer),
        layer: artwork?.layer ?? row.toolOwner(layer),
        artwork: artwork,
        row: row,
        presentation: owner.presentation[row],
        layerLabel: owner.entry.info.label,
        sound: owner.entry.info.kind == BridgeLayerKind.audio,
        valueColumn: valueColumn,
        timingsColumn: timingsColumn,
        baseIndent: baseIndent,
        eyeX: eyeX,
        path: local,
        others: others,
        selectedProperties: artwork?.placement.toLayerPaths(selected) ??
            selected,
        graphColours: artwork == null
            ? colours
            : {
                for (final entry in colours.entries)
                  if (isUnderPath(
                      artwork.placement.propertyRoot, entry.key))
                    artwork.placement.layerPath(entry.key):
                        entry.value,
              },
        onSelectProperty: (key) => onSelectProperty(programme(key)),
        onEditProperty: (key) => onEditProperty(programme(key)),
        keysPickedOn: (key) => keysPickedOn(programme(key)),
        playheadFrame: playheadFrame,
        onSeek: artwork?.seek ?? onSeek,
        onToggle: (key) => onToggle(programme(key)),
        onFoldPaths: onFoldPaths == null ? null : (keys, open) =>
            onFoldPaths(keys.map(programme).toList(), open),
        onChanged: onChanged,
        locked: outside || owner.entry.info.switches.locked ||
            artwork?.info.switches.locked == true,
        camera: camera,
      ), camera),
    );
    if (artwork == null) return _followingCamera(layer, row, line);
    return row is FoldAnimationRow
        ? line(const {})
        : RowPlayhead(frame: artwork.playhead, child: line(const {}));
  }

  if (!owner.shared.containsKey(row)) return controls(row, playheadFrame);
  return Builder(builder: (context) {
    final ui = context.read<LumitUiState>();
    final parts = owner.shared[row]!;
    final batch = <ClipProperty>[
      for (final part in parts)
        if (owner.presentation[part]?.clip case final clip?)
          (layer: clipLayers?[clip.id] ?? owner.entry.layer, clip: clip, row: part, artwork: owner.artwork[part]),
    ];
    final keyed = parts.any((part) => owner.keysOf(part).isNotEmpty);
    LayerFoldRow? last;
    Widget? current;
    return ValueListenableBuilder<int>(
      valueListenable: ui.playheadFrame,
      builder: (_, frame, __) {
        final active = owner.atFrame(row, ui.frameOn(owner.entry.layer, frame));
        if (current == null || last != active) {
          last = active;
          final child = controls(active ?? row, frame, outside: active == null && keyed);
          current = batch.length != parts.length || (owner.artwork.containsKey(row) && row is! FoldTransformRow)
              ? child
              : ClipPropertyEdit(members: batch, active: owner.presentation[active ?? row]!.clip!,
                  playhead: ui.playheadFrame, child: child);
        }
        return current!;
      },
    );
  });
}
Widget _dropLayer(CompositionReference comp, LayerRow row, bool grouped, Widget child) =>
    grouped ? TimelineEntryDrop(comp: comp, id: row.entry.layer.internallayerId, child: child) : child;

class Outline extends StatelessWidget {
  final CompositionReference comp;

  /// The layers as the panel decided them — the same [LayerRow] list the lane
  /// area draws from, so a row's fold-out, its open Sequence view and its
  /// height are one answer rather than two that agree.
  final List<LayerRow> rows;

  /// Every layer in the comp, top of the stack first. The rows are numbered
  /// from this, so a layer keeps its number while a search or the shy filter
  /// hides the rows around it.
  final List<BridgeLayerEntry> stack;

  final List<TimelineGroup> groupOrder;
  final Map<TimelineGroup, double> widths;

  final bool matteToggles;

  /// Which layers and rows are picked and which layer is marked — listened to
  /// rather than read, so a click repaints the rows it changed. See
  /// [TimelineSelection].
  final ValueListenable<TimelineSelection> selection;
  final ValueChanged<String> onSelectProperty;
  final ValueChanged<String> onEditProperty;
  final Set<int> Function(String path) keysPickedOn;

  final void Function(BridgeLayerEntry entry)? onOpenSequence;
  final ValueChanged<String> onToggle;
  final void Function(List<String> paths, bool open)? onFoldPaths;
  final int playheadFrame;
  final ValueChanged<int> onSeek;
  final ValueChanged<LayerReference> onSelect;
  final ValueChanged<String> onHighlight;
  final VoidCallback onChanged;

  /// The drag in flight and the block heights it slides by — the panel's, so
  /// the lanes are working from the same two values.
  final LayerDragState layerDrag;
  final List<double> blockHeights;

  final ValueNotifier<UuidValue?> renameRequest;

  /// What a group header row can be asked to do — the panel's, so the
  /// lane half's combined bar and this half's header act on one set.
  final GroupActions groupActions;

  /// The scroll this list sits in and the height of its viewport — what
  /// [LazyBlocks] windows the stack against, so a long precomp costs the rows
  /// on screen rather than the rows it has.
  final ScrollController vScroll;
  final double viewport;

  /// Whether a layer in hand is this half's alone to draw: graph view, where
  /// there are no lanes beside it for the card to run on into.
  final bool liftWhole;

  final List<Object?>? memo;

  const Outline({
    super.key,
    required this.comp,
    required this.rows,
    required this.stack,
    required this.groupOrder,
    required this.widths,
    required this.matteToggles,
    required this.selection,
    required this.onSelectProperty,
    required this.onEditProperty,
    required this.keysPickedOn,
    this.onOpenSequence,
    required this.onToggle,
    this.onFoldPaths,
    required this.playheadFrame,
    required this.onSeek,
    required this.onSelect,
    required this.onHighlight,
    required this.onChanged,
    required this.layerDrag,
    required this.blockHeights,
    required this.renameRequest,
    required this.groupActions,
    required this.vScroll,
    required this.viewport,
    this.liftWhole = false,
    this.memo,
  });

  @override
  Widget build(BuildContext context) {
    // The column geometry is the same for every row, so it is worked out once
    // here rather than once per fold row of every layer.
    final valueColumn = valueColumnFor(groupOrder, widths);
    final timingsColumn = timingsColumnFor(groupOrder, widths);
    final baseIndent = identityStart(groupOrder, widths);
    final eyeX = switchesStart(groupOrder, widths);
    // The rows on screen, which is what a drag and a multi-row command act
    // on.
    final layers = [for (final row in rows) if (row.bodyDrawn) row.entry];
    final grouped = layers.length != rows.length;
    final numbers = {
      for (var i = 0; i < stack.length; i++)
        stack[i].layer.internallayerId.toString(): i + 1,
    };
    return LazyBlocks(
      owner: comp,
      rowAt: (i) => rows[i].id,
      // Named for the same reason the lane half's band is: a zoom is
      // the lanes' business, so a budget test needs to be able to read this
      // half's paint count and find it unmoved.
      key: const ValueKey<String>('tl-outline-blocks'),
      controller: vScroll,
      heights: blockHeights,
      viewport: viewport,
      raised: layerDrag.raised,
      memo: memo,
      builder: (context, i) {
        final idle = <LayerFoldRow, Widget>{};
        Widget property(LayerFoldRow row, LayerSelection mine) {
          final path = rows[i].pathOf(row);
          Widget controls() => timelinePropertyRow(
            owner: rows[i], row: row, comp: comp,
            onPointerDown: (_) => onHighlight(rows[i].id),
            valueColumn: valueColumn, timingsColumn: timingsColumn,
            baseIndent: baseIndent, eyeX: eyeX,
            others: mine.otherProperties[path] ?? const [],
            selected: mine.properties, colours: mine.colours,
            onSelectProperty: onSelectProperty, onEditProperty: onEditProperty,
            keysPickedOn: keysPickedOn, playheadFrame: playheadFrame,
            onSeek: onSeek, onToggle: onToggle, onFoldPaths: onFoldPaths,
            onChanged: onChanged,
          );
          if (rows[i].shared.containsKey(row) ||
              mine.otherProperties.containsKey(path) ||
              mine.properties.any((p) => p == path || isUnderPath(path, p))) {
            return controls();
          }
          return idle.putIfAbsent(row, controls);
        }

        return LayerDragSlide(
          drag: layerDrag,
          heights: blockHeights,
          index: i,
          // The left end of the one card a layer in hand is drawn as, or the
          // whole of it where the card stops at this half's edge.
          side: liftWhole ? LiftSide.whole : LiftSide.leading,
          // **The selection is listened to here, one layer at a time.** A
          // click that lights a row must not redraw the layers it did not
          // touch, and this is the seam that decides that.
          child: LayerBlock(
            selection: selection,
            layerId: rows[i].id,
            ownsPath: rows[i].ownsPath,
            graphLayer: rows[i].layerEntry?.layer,
            audioOnly: rows[i].layerEntry?.info.kind == BridgeLayerKind.audio ||
                rows[i].layerEntry?.info.kind == BridgeLayerKind.bus,
            onEffectDropped: !rows[i].bodyDrawn ? null : (data) =>
                data.landOn(rows[i].entry.layer,
                    atFrame: Provider.of<LumitUiState>(context, listen: false)
                        .playheadFrame
                        .value).then((_) => onChanged()),
            builder: (context, mine) => Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                if (rows[i].groupHeader != null)
                  TimelineEntryDrop(
                    comp: comp, id: rows[i].groupHeader!.group.id, group: true,
                    child: NoRowMarquee(child: GroupOutlineRow(
                    raised: layerDrag.raised, index: i,
                    key: ValueKey<String>('tl-group-${rows[i].groupHeader!.id}'),
                    header: rows[i].groupHeader!,
                    groupOrder: groupOrder,
                    widths: widths,
                    actions: groupActions,
                    renameRequest: renameRequest,
                  ))),
                // The header's own effect lanes, under the header and
                // above the carrier's body — the same FoldRow the layer fold
                // draws, with the carrier's layer as the write road (the engine
                // routes a group instance by its shared lookup).
                for (final row in rows[i].drawnGroupRows)
                  Listener(
                    onPointerDown: (_) => onHighlight(rows[i].id),
                    child: NoRowMarquee(child: _followingCamera(rows[i].entry.layer, row, (camera) => FoldRow(
                      key: ValueKey<String>(
                          'tl-keys-prop-${foldRowPath(rows[i].id, row)}'),
                      comp: onClock(comp, rows[i].entry.layer),
                      layer: rows[i].entry.layer,
                      row: row,
                      valueColumn: valueColumn,
                      timingsColumn: timingsColumn,
                      baseIndent: baseIndent +
                          (rows[i].depth.clamp(0, 5) + 1) * groupIndent -
                          8,
                      eyeX: eyeX,
                      path: foldRowPath(rows[i].id, row),
                      others: mine.otherProperties[
                              foldRowPath(rows[i].id, row)] ??
                          const [],
                      selectedProperties: mine.properties,
                      graphColours: mine.colours,
                      onSelectProperty: onSelectProperty,
                      onEditProperty: onEditProperty,
                      keysPickedOn: keysPickedOn,
                      playheadFrame: playheadFrame,
                      onSeek: onSeek,
                      onToggle: onToggle,
                      onFoldPaths: onFoldPaths,
                      onChanged: onChanged,
                      locked: false,
                      camera: camera,
                    ))),
                  ),
                // A shut fold draws the header and nothing else: the carrier's
                // own row is one of the rows the fold hid.
                if (rows[i].bodyDrawn)
                  _dropLayer(comp, rows[i], grouped, OutlineRow(
                    key: ValueKey<String>('tl-row-${rows[i].id}'),
                    comp: comp,
                    entry: rows[i].entry,
                    onOpenSequence: hasTimelineClips(rows[i].entry) ||
                            rows[i].captions
                        ? () => onOpenSequence?.call(rows[i].entry)
                        : null,
                    clipsOpen: rows[i].sequenceExtra != null,
                    layers: layers,
                    stack: stack,
                    number: numbers[rows[i].id] ?? i + 1,
                    groupOrder: groupOrder,
                    widths: widths,
                    matteToggles: matteToggles,
                    index: i,
                    count: rows.length,
                    groupDrag: grouped,
                    depth: rows[i].depth,
                    selected: mine.selected,
                    highlighted: mine.highlighted,
                    others: mine.others,
                    open: rows[i].layerPropertiesOpen,
                    hasAudio: rows[i].hasAudio,
                    hasPicture: rows[i].hasPicture,
                    onToggleOpen: () => onToggle(rows[i].id),
                    onSelect: () => onSelect(rows[i].entry.layer),
                    onChanged: onChanged,
                    layerDrag: layerDrag,
                    renameRequest: renameRequest,
                    blockHeights: blockHeights,
                  )),
                // The room the lanes draw an open sequence view in. The
                // outline has nothing to put here — the clips and their envelope are
                // the lane's to draw — but it must leave exactly the same gap, or
                // every row below this one sits at a different height on the two
                // sides of the Timeline and the halves stop lining up. Both sides
                // ask the same [LayerRow], so the gap and the view cannot be
                // opened by one half and not the other.
                if (rows[i].bodyDrawn && (rows[i].sequenceExtra ?? 0) > 0)
                  SizedBox(
                    key: ValueKey<String>('tl-seq-room-${rows[i].id}'),
                    height: rows[i].sequenceExtra,
                  ),
                if (rows[i].bodyDrawn)
                  for (final row in rows[i].drawnRows)
                    property(row, mine),
              ],
            ),
          ),
        );
      },
    );
  }
}
