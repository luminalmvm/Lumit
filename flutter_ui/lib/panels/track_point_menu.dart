import 'package:flutter/foundation.dart' show setEquals;
import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/src/rust/api/layer/tracking.dart';
import 'package:uuid/uuid.dart';

import '../l10n/strings.dart';
import '../shell/menu_bar_frb.dart' show MenuEntry;
import '../state/point_tracking.dart';
import '../state/tools.dart';
import '../widgets/layer_picker.dart';
import 'layer_link.dart' show withAncestors;
import 'timeline_layer_menu_frb.dart' show showMenuEntriesAt;

({bool back, bool on}) trackStepsAt(LumitUiState ui, LayerReference layer) {
  final info = ui.model.byId(layer.internallayerId)?.info;
  final now = ui.playheadFrame.value;
  return (
    back: info != null && now > info.inFrame,
    on: info != null && now < info.outFrame - 1,
  );
}

List<MenuEntry> trackPointEntries(
  LumitUiState ui,
  LayerReference layer, {
  required VoidCallback onRename,
}) {
  final tracking = ui.pointTracking;
  final ids = [for (final point in tracking.picked(layer)) point.id];
  final marks = [
    for (final mark in tracking.marks(layer))
      if (ids.contains(mark.id)) mark,
  ];
  final frame = ui.playheadFrame.value;
  final steps = trackStepsAt(ui, layer);
  MenuEntry track(String label, BridgeTrackWay way, bool can) =>
      MenuEntry(label, can ? () => tracking.track(layer, ids, way) : null);
  return [
    track(l10n.trackPoints, BridgeTrackWay.both, true),
    track(l10n.trackForwards, BridgeTrackWay.forwards,
        marks.any((m) => m.after)),
    track(l10n.trackBackwards, BridgeTrackWay.backwards,
        marks.any((m) => m.before)),
    track(l10n.trackForwardOne, BridgeTrackWay.next, steps.on),
    track(l10n.trackBackOne, BridgeTrackWay.previous, steps.back),
    MenuEntry.divider(),
    MenuEntry(
        l10n.trackRemoveKey,
        marks.any((m) => m.key)
            ? () => tracking.edit(layer, () => layer.removeTrackKeys(frame: frame, ids: ids))
            : null),
    MenuEntry(
        l10n.trackClearAfter,
        () => tracking
            .edit(layer, () => layer.clearTracksAfter(frame: frame, ids: ids))),
    MenuEntry.divider(),
    MenuEntry(l10n.rename, ids.length == 1 ? onRename : null,
        action: 'layer.rename'),
    MenuEntry(l10n.delete, () => tracking.deletePicked(layer),
        action: 'edit.delete.selection'),
  ];
}

List<MenuEntry> trackingEntries(LumitUiState ui, LayerReference layer) {
  final tracking = ui.pointTracking;
  final ids = [for (final point in tracking.pointsOf(layer)) point.id];
  final can = ids.isNotEmpty && !tracking.running;
  return [
    MenuEntry(l10n.trackAll, can ? () => tracking.track(layer, ids) : null),
    MenuEntry(
        tracking.pointsOf(layer).any((p) => p.surface)
            ? l10n.trackingDeleteAll
            : l10n.trackDeleteAll,
        can ? () => tracking.delete(layer, ids) : null),
  ];
}

List<LayerChoice> followChoices(LumitUiState ui, BridgeLayerEntry entry,
    [List<BridgeLayerEntry>? picked]) {
  if (!canFollowPoints(entry)) return const [];
  final id = entry.layer.internallayerId;
  final all = ui.model.layers;
  final at = all.indexWhere((e) => e.layer.internallayerId == id);
  final tracking = ui.pointTracking;
  final frame = ui.playheadFrame.value;
  final trackable = [
    for (final e in [...all.skip(at + 1), ...all.take(at)])
      if (canTrackPoints(e) &&
          !withAncestors(all, e.layer.internallayerId).contains(id))
        e,
  ];
  final tracked = [
    for (final e in trackable)
      if (e.info.trackedPoints.isNotEmpty) e,
  ];
  final follows = entry.info.follows;
  bool on(BridgeLayerEntry e, List<UuidValue> points) =>
      follows != null &&
      entry.info.parent == e.layer.internallayerId &&
      setEquals(follows.points.toSet(), points.toSet());
  LayerChoice choice(
          BridgeLayerEntry e, String name, List<UuidValue> points) =>
      (
        label: tracked.length > 1 ? l10n.trackPointOn(name, e.info.name) : name,
        picked: on(e, points),
        apart: false,
        onPicked: () => tracking.follow(
            [for (final e in picked ?? [entry]) e.layer], e.layer, points),
      );
  final open = trackable
      .where((e) => !e.info.switches.locked && e.info.switches.visible);
  final to = open
          .where((e) => e.info.inFrame <= frame && frame < e.info.outFrame)
          .firstOrNull ??
      open.firstOrNull;
  return [
    if (to != null && (picked?.length ?? 1) == 1)
      (
        label: l10n.trackOnLayer(to.info.name),
        picked: false,
        apart: true,
        onPicked: () => tracking.startFor(entry.layer, to.layer),
      ),
    if (to != null && (picked?.length ?? 1) == 1 && canPin(entry))
      (
        label: l10n.trackSurfaceOnLayer(to.info.name),
        picked: false,
        apart: false,
        onPicked: () => tracking.startFor(
            entry.layer, to.layer, ToolMode.trackSurface),
      ),
    for (final e in tracked) ...[
      for (final point in e.info.trackedPoints)
        if (!point.surface || canPin(entry)) choice(e, point.name, [point.id]),
      if ([
        for (final point in e.info.trackedPoints)
          if (!point.surface) point.id,
      ]
          case final points when points.length > 1)
        choice(e, l10n.trackAllPoints, points),
    ],
  ];
}

List<MenuEntry> followEntries(LumitUiState ui, BridgeLayerEntry entry,
        List<BridgeLayerEntry> unlocked) =>
    [
      for (final (i, choice) in followChoices(ui, entry, unlocked).indexed) ...[
        if (i == 0 || choice.apart) MenuEntry.divider(),
        MenuEntry(choice.label, unlocked.isEmpty ? null : choice.onPicked,
            checked: choice.picked),
      ],
    ];

String? followLabel(BridgeLayerInfo info) => switch (info.follows) {
      null => null,
      final follows when follows.names.length == 1 => follows.names.single,
      final follows => l10n.trackFollowsPoints(follows.points.length),
    };

Future<void> showPinMenu(
  BuildContext context,
  Offset at,
  LumitUiState ui,
  LayerReference tracked,
  UuidValue surface,
) {
  final tracking = ui.pointTracking;
  final on = {
    for (final entry in tracking.followersOf(tracked, [surface]))
      entry.layer.internallayerId,
  };
  return showMenuEntriesAt(context, at, [
    for (final (i, entry) in ui.model.layers.indexed)
      if (tracking.mayFollow(entry, tracked, pin: true))
        MenuEntry(
          numberedLayer(i + 1, entry.info.name),
          () => on.contains(entry.layer.internallayerId)
              ? tracking.detach(entry.layer)
              : tracking.pin([entry.layer], tracked, surface),
          checked: on.contains(entry.layer.internallayerId),
        ),
  ]);
}

Future<void> showAttachMenu(
  BuildContext context,
  Offset at,
  LumitUiState ui,
  LayerReference tracked,
  List<UuidValue> points,
) {
  final tracking = ui.pointTracking;
  final ways = tracking.waysFor(tracked, points);
  final on = {
    for (final entry in tracking.followersOf(tracked, points))
      entry.layer.internallayerId,
  };
  final all = ui.model.layers;
  return showMenuEntriesAt(context, at, [
    for (final (i, entry) in all.indexed)
      if (tracking.mayFollow(entry, tracked))
        MenuEntry(
          numberedLayer(i + 1, entry.info.name),
          () => on.contains(entry.layer.internallayerId)
              ? tracking.detach(entry.layer)
              : tracking.attach([entry.layer], tracked, points),
          checked: on.contains(entry.layer.internallayerId),
        ),
    MenuEntry(l10n.trackNewNull, () => tracking.addNull(tracked, points)),
    MenuEntry.divider(),
    for (final (label, on, turned) in [
      (
        l10n.transformPosition,
        ways.position,
        (position: !ways.position, rotation: ways.rotation, scale: ways.scale),
      ),
      (
        l10n.transformRotation,
        ways.rotation,
        (position: ways.position, rotation: !ways.rotation, scale: ways.scale),
      ),
      (
        l10n.transformScale,
        ways.scale,
        (position: ways.position, rotation: ways.rotation, scale: !ways.scale),
      ),
    ])
      MenuEntry(label, () => tracking.setWays(tracked, points, turned),
          checked: on),
  ]);
}
