import 'dart:math';

import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/src/rust/api/cut/fold/decompose.dart';
import 'package:uuid/uuid.dart';

import '../theme/theme.dart';
import 'timeline_extras_frb.dart';

typedef UnpackLane = ({UuidValue id, double top, double height, double bottom});

Map<int, List<BridgeUnpackRow>> unpackSlots(List<BridgeUnpackRow> rows,
    List<UuidValue> lanes, Map<UuidValue, int> order,
    {bool? audio}) {
  final inserts = <int, List<BridgeUnpackRow>>{};
  for (final row in rows) {
    final at = row.insertAt;
    if (at == null || audio != null && audio != row.audioOnly) continue;
    final next = lanes.indexWhere((id) => (order[id] ?? -1) >= at);
    final slot = next < 0 ? lanes.length : next;
    (inserts[slot] ??= []).add(row);
  }
  return inserts;
}

Widget unpackGhosts(LumitTheme theme, TimelineAxis axis,
    List<BridgeUnpackRow> rows, List<UnpackLane> lanes,
    {required Map<UuidValue, int> order,
    required double top,
    required double bottom,
    required double rowHeight,
    bool? audio,
    bool fromBottom = false}) {
  final tracks = {for (final (i, lane) in lanes.indexed) lane.id: i};
  final inserts = unpackSlots(rows, [for (final lane in lanes) lane.id], order,
      audio: audio);
  final children = <Widget>[];
  void draw(BridgeUnpackRow row, double y, double height) {
    if (y + height <= top || y >= bottom) return;
    final tint = row.audioOnly ? timelineAudioTint(theme, 0) : theme.m.drop;
    final compact = height < (theme.small.fontSize ?? 12) + 4;
    for (final clip in row.clips) {
      final left = axis.xOf(clip.startFrame.toDouble());
      final right = axis.xOf(clip.endFrame.toDouble());
      if (right < 0 || left > axis.width) continue;
      final width = max(2.0, right - left);
      children.add(Positioned(
        left: left,
        width: width,
        top: y + min(1.0, height / 5),
        height: max(1.0, height - 2),
        child: Container(
          alignment: Alignment.centerLeft,
          padding: const EdgeInsets.symmetric(horizontal: 6),
          decoration: BoxDecoration(
            color: Color.alphaBlend(tint.withValues(alpha: 0.22),
                theme.m.raised.withValues(alpha: 0.86)),
            border: Border.all(color: tint, width: 1.5),
            borderRadius: BorderRadius.circular(theme.m.timeline.barRadius),
          ),
          child: compact || width < 18
              ? null
              : Text(clip.label,
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: theme.small.copyWith(color: theme.textPrimary)),
        ),
      ));
    }
  }

  for (final entry in inserts.entries) {
    final i = entry.key;
    final fresh = entry.value;
    final start = i == 0 ? top : lanes[i - 1].bottom;
    final end = i == lanes.length ? bottom : lanes[i].top;
    final h = min(rowHeight, (end - start) / fresh.length);
    if (h <= 0) continue;
    final y = (i == 0 && (lanes.isNotEmpty || fromBottom))
        ? end - h * fresh.length
        : start;
    for (final (j, row) in fresh.indexed) {
      draw(row, y + j * h, h);
    }
  }
  for (final row in rows) {
    if (row.insertAt != null) continue;
    final i = tracks[row.layer];
    if (i == null) continue;
    final lane = lanes[i];
    draw(row, lane.top, lane.height);
  }
  return Stack(children: children);
}
