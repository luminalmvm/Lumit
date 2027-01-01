import 'dart:math' as math;

import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/src/rust/api/layer/tracking.dart';
import 'package:provider/provider.dart';

import '../l10n/strings.dart';
import '../state/point_tracking.dart';
import '../state/timeline_columns.dart';
import '../widgets/controls.dart';
import 'fx_section.dart' show fxKeyframeGutter;
import 'layer_link.dart' show PointSpot, pointSpots;
import 'timeline_bar_frb.dart' show paintSummaryFrames;
import 'timeline_extras_frb.dart' show TimelineAxis;
import 'timeline_layer_menu_frb.dart' show showMenuEntriesAt;
import 'timeline_mask_rows_frb.dart' show InlineRename, RowButton;
import 'track_point_menu.dart';
import '../theme/theme.dart';

class TrackPointRow extends StatefulWidget {
  final LayerReference layer;
  final BridgeTrackedPoint point;
  final ValueColumn valueColumn;
  final VoidCallback onLabelTap;

  const TrackPointRow({
    super.key,
    required this.layer,
    required this.point,
    required this.valueColumn,
    required this.onLabelTap,
  });

  @override
  State<TrackPointRow> createState() => _TrackPointRowState();
}

class _TrackPointRowState extends State<TrackPointRow>
    with InlineRename<TrackPointRow> {
  LumitUiState get _ui => Provider.of<LumitUiState>(context, listen: false);
  PointTracking get _tracking => _ui.pointTracking;
  late final ValueNotifier<String?> _requests;

  @override
  String get renameCurrent => widget.point.name;

  @override
  void renameCommit(String name) => _tracking.edit(widget.layer, () => widget.layer.renameTrackPoint(id: widget.point.id, name: name));

  @override
  void initState() {
    super.initState();
    pointSpots.add(_spotAt);
    _requests = _ui.renameItemRequest..addListener(_onRenameRequest);
  }

  void _onRenameRequest() {
    if (_requests.value != '${widget.point.id}') return;
    _requests.value = null;
    startRename();
  }

  @override
  void dispose() {
    pointSpots.remove(_spotAt);
    _requests.removeListener(_onRenameRequest);
    super.dispose();
  }

  PointSpot? _spotAt(Offset at) {
    final box = context.findRenderObject();
    if (box is! RenderBox || !box.attached || !box.hasSize) return null;
    if (!box.size.contains(box.globalToLocal(at))) return null;
    return (
      layer: widget.layer,
      points: [widget.point.id],
      box: MatrixUtils.transformRect(
          box.getTransformTo(null), Offset.zero & box.size),
      row: true,
    );
  }

  void _move(BridgeTrackMark from, {double? x, double? y}) =>
      _tracking.edit(widget.layer, () => widget.layer.moveTrackPoints(
            frame: _ui.playheadFrame.value,
            moves: [
              BridgePointMove(id: from.id, x: x ?? from.x, y: y ?? from.y)
            ],
          ));

  void _menu(Offset at) {
    if (_tracking.running) return;
    final picked = _tracking.picked(widget.layer);
    if (!picked.any((p) => p.id == widget.point.id)) {
      _tracking.pick(widget.layer, [widget.point.id]);
    }
    showMenuEntriesAt(context, at,
        trackPointEntries(_ui, widget.layer, onRename: startRename));
  }

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    final point = widget.point;
    final room = widget.valueColumn.width + widget.valueColumn.rightInset;
    final values = math.min(2 * valueCellWidth + 4, room);
    return GestureDetector(
      behavior: HitTestBehavior.opaque,
      onSecondaryTapUp: (details) => _menu(details.globalPosition),
      child: Row(
        children: [
          SizedBox(
            width: fxKeyframeGutter + 6,
            child: Center(
              child: Container(
                width: 9,
                height: 9,
                decoration: BoxDecoration(
                  color: t.labelColour(point.colour),
                  borderRadius: BorderRadius.circular(2),
                ),
              ),
            ),
          ),
          const SizedBox(width: 4),
          Expanded(
            child: renameName(
              nameKey: 'tl-track-name-${point.id}',
              editorKey: 'tl-track-rename-${point.id}',
              style: t.body,
              onTap: widget.onLabelTap,
            ),
          ),
          if (point.gaps > 0)
            RowButton(
              key: ValueKey<String>('tl-track-gaps-${point.id}'),
              label: l10n.trackGaps(point.gaps),
              onTap: (_) => _tracking.nextGap(widget.layer, point.id),
            )
          else if (point.matched case final matched?)
            Text('${(matched * 100).round()}%',
                style: t.mono.copyWith(color: t.textMuted)),
          const SizedBox(width: 6),
          SizedBox(
            width: values,
            child: ListenableBuilder(
              listenable:
                  Listenable.merge([_ui.playheadFrame, _ui.model, _tracking]),
              builder: (context, _) => _position(),
            ),
          ),
          SizedBox(width: room - values),
        ],
      ),
    );
  }

  Widget _position() {
    final id = widget.point.id;
    final mark =
        _tracking.marks(widget.layer).where((m) => m.id == id).firstOrNull;
    if (mark == null) return const SizedBox.shrink();
    Widget cell(String axis, double value, void Function(double) write) =>
        Expanded(
          child: DragValueField(
            key: ValueKey<String>('tl-track-$axis-$id'),
            value: value,
            min: -1000000,
            max: 1000000,
            decimals: 1,
            onChanged: (v) => write(v.toDouble()),
          ),
        );
    return Row(
      children: [
        cell('x', mark.x, (v) => _move(mark, x: v)),
        const SizedBox(width: 4),
        cell('y', mark.y, (v) => _move(mark, y: v)),
      ],
    );
  }
}

class TrackPointLane extends StatelessWidget {
  final LayerReference layer;
  final BridgeTrackedPoint point;
  final TimelineAxis axis;

  const TrackPointLane({
    super.key,
    required this.layer,
    required this.point,
    required this.axis,
  });

  @override
  Widget build(BuildContext context) {
    final ui = Provider.of<LumitUiState>(context, listen: false);
    return ListenableBuilder(
      listenable: ui.pointTracking,
      builder: (context, _) {
        final lane = ui.pointTracking.lanes(layer)[point.id];
        if (lane == null) return const SizedBox.shrink();
        return CustomPaint(
          key: ValueKey<String>('tl-track-lane-${point.id}'),
          size: Size(axis.width, double.infinity),
          painter: _TrackLanePainter(
              lane, axis, ThemeScope.of(context).theme),
        );
      },
    );
  }
}

class _TrackLanePainter extends CustomPainter {
  final BridgeTrackLane lane;
  final TimelineAxis axis;
  final LumitTheme theme;

  const _TrackLanePainter(this.lane, this.axis, this.theme);

  (Color, double)? _look(TrackCode code) {
    if (code.stale) return (theme.textMuted, 0.2);
    if (code.hidden) return (theme.warning, 0.1);
    if (!code.followed) return null;
    final score = code.score;
    final high = ((score - 0.8) / 0.2).clamp(0.25, 1.0);
    return (
      score < 0.87 ? theme.warning : theme.success,
      0.56 * (high * 4).round() / 4
    );
  }

  @override
  void paint(Canvas canvas, Size size) {
    final frames = lane.frames;
    final view = canvas.getLocalClipBounds();
    final per = axis.perFrame;
    if (per <= 0 || view.isEmpty) return;
    final from =
        math.max(0, axis.frameAtExact(view.left).floor() - lane.first - 1);
    final to = math.min(
        frames.length, axis.frameAtExact(view.right).ceil() - lane.first + 2);
    final gap = per >= 4 ? 1.0 : 0.0;
    final paint = Paint();
    for (var i = from; i < to;) {
      final look = _look(TrackCode(frames[i]));
      var end = i + 1;
      while (gap == 0 &&
          end < to &&
          _look(TrackCode(frames[end])) == look) {
        end++;
      }
      if (look case (final colour, final high)) {
        final left = axis.xOf(lane.first + i - 0.5);
        final right = axis.xOf(lane.first + end - 0.5) - gap;
        final half = math.max(1.0, size.height * high / 2);
        canvas.drawRect(
            Rect.fromLTRB(left, size.height / 2 - half, right,
                size.height / 2 + half),
            paint..color = colour.withValues(alpha: 0.8));
      }
      i = end;
    }
    paintSummaryFrames(canvas, Offset.zero & size, axis, [
      for (var i = from; i < to; i++)
        if (TrackCode(frames[i]).key) (lane.first + i).toDouble(),
    ], (colour: theme.textPrimary, outlined: false));
  }

  @override
  bool shouldRepaint(_TrackLanePainter old) =>
      old.lane != lane ||
      old.theme != theme ||
      old.axis.frames != axis.frames ||
      old.axis.width != axis.width ||
      old.axis.inset != axis.inset;

  @override
  bool? hitTest(Offset position) => false;
}
