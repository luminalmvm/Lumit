import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:flutter/widgets.dart' show Matrix4;
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/panels/camera_track_display_frb.dart'
    show trackFailureSentence;
import 'package:lumit_flutter/panels/layer_fit.dart' show shownFrame;
import 'package:lumit_flutter/panels/layer_fold_frb.dart'
    show asOneUndoStep, trackPointPath, trackPointsIn, trackingPath;
import 'package:lumit_flutter/panels/layer_link.dart' show withAncestors;
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/src/rust/api/layer/tracking.dart';
import 'package:uuid/uuid.dart';

import '../l10n/strings.dart';
import 'tools.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';

const Duration _poll = Duration(milliseconds: 80);

bool canTrackPoints(BridgeLayerEntry? entry) => switch (entry?.info.kind) {
      BridgeLayerKind.footage || BridgeLayerKind.precomp => true,
      BridgeLayerKind.sequence => entry!.info.clips
          .any((clip) => clip.solid == null && !clip.sourceIsAdjustment),
      _ => false,
    };

bool canFollowPoints(BridgeLayerEntry entry) => switch (entry.info.kind) {
      BridgeLayerKind.audio || BridgeLayerKind.bus => false,
      _ => true,
    };

bool canPin(BridgeLayerEntry entry) => switch (entry.info.kind) {
      BridgeLayerKind.footage ||
      BridgeLayerKind.solid ||
      BridgeLayerKind.precomp ||
      BridgeLayerKind.text ||
      BridgeLayerKind.shape ||
      BridgeLayerKind.sequence =>
        true,
      _ => false,
    };

BridgeTrackedPoint? surfaceAmong(Iterable<BridgeTrackedPoint> points) =>
    points.length == 1 && points.single.surface ? points.single : null;

typedef Ways = ({bool position, bool rotation, bool scale});

typedef CarriedPlace = ({Matrix4 place, bool whole});

class PointTracking extends ChangeNotifier {
  PointTracking(this._ui, this._app) {
    _ui.selectedLayers.addListener(_onSelection);
  }

  final LumitUiState _ui;
  final LumitState _app;

  LayerReference? _running;
  List<UuidValue> _followed = const [];
  BridgeTrackWay _way = BridgeTrackWay.both;
  int _from = 0;
  int _tick = 0;
  Timer? _timer;
  BridgePointRun? run;
  LayerReference? _waiting;
  LayerReference? _waitingOn;
  (Set<UuidValue>, Ways)? _chosen;

  final _marks = <UuidValue, (Object, List<BridgeTrackMark>)>{};
  final _lanes = <UuidValue, (Object, Map<UuidValue, BridgeTrackLane>)>{};
  final _pictures = <UuidValue, (Object, BridgeTrackPicture?)>{};
  final _carried = <UuidValue, (Object, CarriedPlace?)>{};

  bool get running => _running != null;
  LayerReference? get runningOn => _running;

  bool get grid => _grid;
  bool _grid = false;
  set grid(bool on) {
    _grid = on;
    notifyListeners();
  }

  LayerReference? get waiting => _waiting;
  set waiting(LayerReference? layer) {
    if (_waiting == layer) return;
    _waiting = layer;
    notifyListeners();
  }

  void _onSelection() {
    final on = _ui.selectedLayerIds;
    if (running ||
        _waiting == null ||
        _ui.tools.tool.group == ToolGroup.track ||
        on.length == 1 && on.contains(_waitingOn?.internallayerId)) {
      return;
    }
    waiting = null;
  }

  bool mayFollow(BridgeLayerEntry? entry, LayerReference tracked,
          {bool pin = false}) =>
      entry != null &&
      (pin ? canPin(entry) : canFollowPoints(entry)) &&
      !entry.info.switches.locked &&
      !withAncestors(_ui.model.layers, tracked.internallayerId)
          .contains(entry.layer.internallayerId);

  BridgeLayerEntry? waitingFor(
      LayerReference tracked, Iterable<BridgeTrackedPoint> points) {
    final pin = surfaceAmong(points) != null;
    if (!pin && points.any((p) => p.surface)) return null;
    final entry = switch (_waiting) {
      final to? => _ui.model.byId(to.internallayerId),
      null => null,
    };
    return mayFollow(entry, tracked, pin: pin) ? entry : null;
  }

  LayerReference? get pickedOn {
    for (final path in _ui.selectedProperties.value) {
      final at = path.indexOf('/tracking/');
      if (at < 0) continue;
      final owner = path.substring(0, at);
      for (final entry in _ui.model.layers) {
        if ('${entry.layer.internallayerId}' == owner) return entry.layer;
      }
    }
    return null;
  }

  List<BridgeLayerEntry> followersOf(
          LayerReference tracked, Iterable<UuidValue> points) =>
      [
        for (final entry in _ui.model.layers)
          if (entry.info.follows case final follows?
              when entry.info.parent == tracked.internallayerId &&
                  setEquals(follows.points.toSet(), points.toSet()))
            entry,
      ];

  Ways waysFor(LayerReference tracked, List<UuidValue> points) {
    final follows = followersOf(tracked, points).firstOrNull?.info.follows;
    if (follows != null) {
      return (
        position: follows.position,
        rotation: follows.rotation,
        scale: follows.scale,
      );
    }
    final several = points.length > 1;
    return switch (_chosen) {
      (final on, final ways) when setEquals(on, points.toSet()) => ways,
      _ => (position: true, rotation: several, scale: several),
    };
  }

  void setWays(LayerReference tracked, List<UuidValue> points, Ways ways) {
    _chosen = (points.toSet(), ways);
    final followers = followersOf(tracked, points);
    _attach([for (final entry in followers) entry.layer], tracked, points, ways);
    notifyListeners();
  }

  List<BridgeTrackedPoint> pointsOf(LayerReference layer) =>
      _ui.model.byId(layer.internallayerId)?.info.trackedPoints ?? const [];

  List<BridgeTrackedPoint> picked(LayerReference layer) {
    final ids = trackPointsIn(
        _ui.selectedProperties.value, '${layer.internallayerId}').toSet();
    if (ids.isEmpty) return const [];
    return [
      for (final point in pointsOf(layer))
        if (ids.contains(point.id)) point,
    ];
  }

  void pick(LayerReference layer, Iterable<UuidValue> ids) {
    final owner = '${layer.internallayerId}';
    if (_ui.selectedLayerIds.length != 1 ||
        !_ui.selectedLayerIds.contains(layer.internallayerId)) {
      _ui.setSelection([layer]);
    }
    final paths = [for (final id in ids) trackPointPath(owner, id)];
    if (paths.length == 1) {
      _ui.requestSelectProperty(paths.single);
    } else {
      _ui.selectedProperties.value = List.unmodifiable(paths);
    }
  }

  BridgeTrackPicture? picture(LayerReference layer) {
    final key = (_ui.playheadFrame.value, _ui.model.heldRevision);
    final held = _pictures[layer.internallayerId];
    if (held != null && held.$1 == key) return held.$2;
    BridgeTrackPicture? read;
    try {
      read = layer.trackPicture(frame: _ui.playheadFrame.value);
    } catch (_) {}
    _pictures[layer.internallayerId] = (key, read);
    return read;
  }

  CarriedPlace? carried(BridgeLayerEntry entry, int frame) {
    if (entry.info.follows == null) return null;
    final id = entry.layer.internallayerId;
    final key = (frame, _ui.model.heldRevision);
    final held = _carried[id];
    if (held != null && held.$1 == key) return held.$2;
    CarriedPlace? read;
    try {
      if (entry.layer.carriedByPoints(frame: frame) case final on?) {
        final m = on.rows;
        read = (
          place: Matrix4(m[0], m[3], 0, m[6], m[1], m[4], 0, m[7], 0, 0, 1, 0,
              m[2], m[5], 0, m[8]),
          whole: on.whole,
        );
      }
    } catch (_) {}
    _carried[id] = (key, read);
    return read;
  }

  List<BridgeTrackMark> marks(LayerReference layer) {
    final picked = trackPointsIn(
        _ui.selectedProperties.value, '${layer.internallayerId}');
    final key = (
      _ui.playheadFrame.value,
      _ui.model.heldRevision,
      _tick,
      picked.join(),
    );
    final held = _marks[layer.internallayerId];
    if (held != null && held.$1 == key) return held.$2;
    List<BridgeTrackMark> read;
    try {
      read = layer.trackMarks(frame: _ui.playheadFrame.value, trails: picked);
    } catch (_) {
      read = const [];
    }
    _marks[layer.internallayerId] = (key, read);
    return read;
  }

  Map<UuidValue, BridgeTrackLane> lanes(LayerReference layer) {
    final key = (_ui.model.heldRevision, _tick);
    final held = _lanes[layer.internallayerId];
    if (held != null && held.$1 == key) return held.$2;
    Map<UuidValue, BridgeTrackLane> read;
    try {
      read = {for (final lane in layer.trackLanes()) lane.id: lane};
    } catch (_) {
      read = const {};
    }
    _lanes[layer.internallayerId] = (key, read);
    return read;
  }

  Future<void> track(LayerReference layer, List<UuidValue> ids,
      [BridgeTrackWay way = BridgeTrackWay.both]) async {
    if (running || ids.isEmpty || _refused(layer)) return;
    final on = [
      for (final point in pointsOf(layer))
        if (ids.contains(point.id)) point,
    ];
    final surface = surfaceAmong(on);
    final waiting = waitingFor(layer, on);
    final follower = waiting?.layer;
    final ways = waysFor(layer, ids);
    putAway(layer);
    _ui.stopPlayback(restorePlayhead: false);
    _running = layer;
    _followed = ids;
    _way = way;
    _from = _ui.playheadFrame.value;
    run = null;
    notifyListeners();
    BridgeTrackStart? started;
    try {
      started = await layer.trackPoints(
        frame: _from,
        ids: ids,
        way: way,
        attach: follower == null
            ? null
            : BridgeAttach(
                layer: follower.internallayerId,
                picture: surface == null ? null : _pictureOf(waiting!),
                position: ways.position,
                rotation: ways.rotation,
                scale: ways.scale,
              ),
      );
    } catch (error) {
      _app.postNotice(l10n.trackFailedUnreadable, error: true, cause: error);
    }
    if (started == BridgeTrackStart.busy) _app.postNotice(l10n.planeFailedBusy);
    if (_running != layer) return;
    if (started != BridgeTrackStart.started) {
      _running = null;
      if (follower != null && started == BridgeTrackStart.nothing) {
        follow([follower], layer, ids);
      }
      notifyListeners();
      return;
    }
    _timer = Timer.periodic(_poll, (_) => _read());
  }

  void putAway(LayerReference layer) {
    final to = _waiting;
    if (_ui.tools.tool.group == ToolGroup.track) {
      _ui.tools.select(ToolMode.select);
      _waiting = to;
    }
    _waitingOn = layer;
  }

  void stop() => _running?.stopTracking();

  void _read() {
    final layer = _running;
    if (layer == null) return;
    BridgePointRun? now;
    try {
      now = layer.trackRun();
    } catch (_) {}
    if (now == null || !now.running || now.total > 0) run = now;
    _tick++;
    if (now == null || !now.running) {
      _end(layer, now);
      return;
    }
    if (now.done > 0) _show(layer, now.frame);
    notifyListeners();
  }

  void _show(LayerReference layer, int frame) {
    if (_ui.selectedComp?.internalid == layer.internalcompId) {
      _ui.scrubTo(frame);
    }
  }

  void _end(LayerReference layer, BridgePointRun? last) {
    _timer?.cancel();
    _timer = null;
    _running = null;
    _app.notifyDocumentChanged();
    _ui.model.refreshIfMoved();
    _show(layer, _settled(layer));
    if (last?.failure case final why?) {
      _app.postNotice(trackFailureSentence(why));
    }
    if (followersOf(layer, _followed).any((e) => e.layer == _waiting)) {
      _waiting = null;
    }
    notifyListeners();
  }

  int _settled(LayerReference layer) {
    final step = switch (_way) {
      BridgeTrackWay.both => 0,
      BridgeTrackWay.forwards || BridgeTrackWay.next => 1,
      BridgeTrackWay.backwards || BridgeTrackWay.previous => -1,
    };
    if (step == 0) return _from;
    if (_way == BridgeTrackWay.next || _way == BridgeTrackWay.previous) {
      return _from + step;
    }
    final lane = lanes(layer)[_followed.first];
    if (lane == null) return _from;
    var at = _from - lane.first;
    while (at + step >= 0 &&
        at + step < lane.frames.length &&
        TrackCode(lane.frames[at + step]).followed) {
      at += step;
    }
    return lane.first + at;
  }

  void nextGap(LayerReference layer, UuidValue id) {
    final lane = lanes(layer)[id];
    if (lane == null || running) return;
    final gaps = [
      for (var i = 0; i < lane.frames.length; i++)
        if (TrackCode(lane.frames[i]).hidden &&
            (i == 0 || !TrackCode(lane.frames[i - 1]).hidden))
          lane.first + i,
    ];
    if (gaps.isEmpty) return;
    final now = _ui.playheadFrame.value;
    _ui.scrubTo(gaps.firstWhere((n) => n > now, orElse: () => gaps.first));
    pick(layer, [id]);
  }

  bool _refused(LayerReference layer) {
    final locked =
        _ui.model.byId(layer.internallayerId)?.info.switches.locked ?? false;
    if (locked) _app.postNotice(l10n.layerIsLocked);
    return locked;
  }

  bool edit(LayerReference layer, void Function() write) {
    if (running || _refused(layer)) return false;
    try {
      write();
    } catch (error) {
      _app.postNotice(l10n.editFailed, error: true, cause: error);
      return false;
    }
    _app.notifyDocumentChanged();
    _ui.model.refresh();
    return true;
  }

  bool deletePicked(LayerReference layer) {
    final ids = [for (final point in picked(layer)) point.id];
    return ids.isNotEmpty && delete(layer, ids);
  }

  bool deleteAllPicked() {
    final paths = _ui.selectedProperties.value;
    final on = {
      for (final entry in _ui.model.layers)
        entry.layer: [
          for (final point in paths
                  .contains(trackingPath('${entry.layer.internallayerId}'))
              ? entry.info.trackedPoints
              : picked(entry.layer))
            point.id,
        ],
    }..removeWhere((_, ids) => ids.isEmpty);
    if (on.isEmpty) return false;
    asOneUndoStep(_app.project, () => on.forEach(delete));
    return true;
  }

  bool delete(LayerReference layer, List<UuidValue> ids) => edit(layer, () =>
      layer.deleteTrackPoints(frame: _ui.playheadFrame.value, ids: ids));

  BridgePinned _pictureOf(BridgeLayerEntry entry) {
    final box = shownFrame(entry, _ui, _ui.selectedComp!);
    return BridgePinned(
      x: box.left,
      y: box.top,
      width: box.width,
      height: box.height,
      fill: entry.info.kind != BridgeLayerKind.text &&
          entry.info.kind != BridgeLayerKind.shape,
    );
  }

  void follow(List<LayerReference> layers, LayerReference tracked,
      List<UuidValue> points) {
    final surface = surfaceAmong(
        pointsOf(tracked).where((point) => points.contains(point.id)));
    surface == null
        ? attach(layers, tracked, points)
        : pin(layers, tracked, surface.id);
  }

  void pin(List<LayerReference> layers, LayerReference tracked,
      UuidValue surface) {
    final may = [
      for (final layer in layers)
        if (_ui.model.byId(layer.internallayerId) case final entry?
            when mayFollow(entry, tracked, pin: true))
          entry,
    ];
    if (may.isEmpty) {
      if (layers.isNotEmpty) _refused(layers.first);
      return;
    }
    edit(may.first.layer, () => asOneUndoStep(_app.project, () {
          for (final entry in may) {
            entry.layer.pinToSurface(
              tracked: tracked.internallayerId,
              surface: surface,
              picture: _pictureOf(entry),
              frame: _ui.playheadFrame.value,
            );
          }
        }));
    if (layers.contains(_waiting)) waiting = null;
  }

  void attach(List<LayerReference> layers, LayerReference tracked,
      List<UuidValue> points) {
    final ways = waysFor(tracked, points);
    final may = [
      for (final layer in layers)
        if (mayFollow(_ui.model.byId(layer.internallayerId), tracked)) layer,
    ];
    _attach(may.isEmpty ? layers : may, tracked, points, ways);
    if (layers.contains(_waiting)) waiting = null;
  }

  void _attach(List<LayerReference> layers, LayerReference tracked,
      List<UuidValue> points, Ways ways) {
    if (layers.isEmpty) return;
    edit(layers.first, () => asOneUndoStep(_app.project, () {
          for (final layer in layers) {
            layer.attachToPoints(
              tracked: tracked.internallayerId,
              points: points,
              position: ways.position,
              rotation: ways.rotation,
              scale: ways.scale,
              frame: _ui.playheadFrame.value,
            );
          }
        }));
  }

  void detach(LayerReference layer) =>
      edit(layer, () => layer.setParent(parent: null, frame: _ui.playheadFrame.value));

  void addNull(LayerReference tracked, List<UuidValue> points) {
    final ways = waysFor(tracked, points);
    edit(tracked, () => tracked.addNullOnPoints(
          frame: _ui.playheadFrame.value,
          points: points,
          position: ways.position,
          rotation: ways.rotation,
          scale: ways.scale,
        ));
  }

  void startFor(LayerReference layer, LayerReference tracked,
      [ToolMode tool = ToolMode.trackPoint]) {
    _ui.setSelection([tracked]);
    _ui.tools.select(tool);
    waiting = layer;
  }

  @override
  void dispose() {
    _timer?.cancel();
    _ui.selectedLayers.removeListener(_onSelection);
    super.dispose();
  }
}

extension type const TrackCode(int code) {
  int get _seen => code & 127;
  bool get key => code & 128 != 0;
  bool get stale => _seen == 1;
  bool get hidden => _seen == 2;
  bool get followed => _seen > 1;
  double get score => (_seen - 3).clamp(0, 100) / 100;
}
