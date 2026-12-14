import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/composition/timeline_model.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/src/rust/api/project_item.dart';
import 'package:uuid/uuid.dart';

extension TimelineContent on BridgeLayerInfo {
  bool get hasTimelineSpan => clips.isNotEmpty || switch (kind) {
    BridgeLayerKind.sequence => false,
    BridgeLayerKind.audio => source != null,
    _ => true,
  };
}

class TimelineMedia {
  Map<String, bool> _layers = const {};
  Map<UuidValue, Object> _queries = const {};
  Set<UuidValue> _audioOnly = const {};
  final _rates = <UuidValue, (int, int)>{};
  int _request = 0;
  int _generation = 0;

  Map<String, bool> get audioLayers => _layers;
  Set<UuidValue> get audioOnly => _audioOnly;
  int get generation => _generation;

  bool hasAudio(BridgeLayerEntry entry) =>
      entry.info.sourceSound ??
      _layers[entry.layer.internallayerId.toString()] ??
      (entry.info.kind == BridgeLayerKind.audio ||
          entry.info.kind == BridgeLayerKind.bus);

  bool hasPicture(BridgeLayerEntry entry) =>
      timelinePicture(entry.info, _audioOnly);

  (int, int)? rate(UuidValue? source) => _rates[source];

  void readRates(BridgeTimelineRead update) {
    if (update.changes == null) _rates.clear();
    for (final rate in update.rates) {
      _rates[rate.source] = (rate.num, rate.den);
    }
  }

  void clear() {
    _rates.clear();
    _request++;
    _queries = const {};
    _layers = const {};
    _audioOnly = const {};
    _generation++;
  }

  void read(CompositionReference comp, List<BridgeLayerEntry> entries,
      VoidCallback changed,
      {bool sourcesChanged = false}) {
    final layers = <String, bool>{};
    final queries = <UuidValue, Object>{};
    for (final entry in entries) {
      final id = entry.layer.internallayerId;
      final info = entry.info;
      final sound = info.sourceSound;
      if (sound == true) {
        layers[id.toString()] = true;
      } else if (sound == null) {
        final source = info.source;
        queries[id] = source is ItemReference_Footage ? source.field0 : info;
        if (_layers[id.toString()] == true) layers[id.toString()] = true;
      }
    }
    _layers = layers;
    if (!sourcesChanged && mapEquals(queries, _queries)) return;
    _queries = queries;
    final request = ++_request;
    if (queries.isEmpty) {
      _audioOnly = const {};
      return;
    }
    scheduleMicrotask(() async {
      if (_request != request) return;
      try {
        final answer = await comp.timelineSound(layers: queries.keys.toList());
        if (_request != request) return;
        final found = answer.sounding.toSet();
        final only = answer.audioOnly.toSet();
        var refresh = !setEquals(_audioOnly, only);
        final resolved = Map.of(_layers);
        for (final id in queries.keys) {
          final key = id.toString();
          if (found.contains(id)) {
            refresh |= resolved[key] != true;
            resolved[key] = true;
          } else {
            refresh |= resolved.remove(key) != null;
          }
        }
        if (!refresh) return;
        _layers = resolved;
        _audioOnly = only;
        _generation++;
      } catch (_) {
        if (_request == request) _queries = const {};
        return;
      }
      changed();
    });
  }
}

bool timelinePicture(BridgeLayerInfo info, Set<UuidValue> audioOnly) =>
    switch (info.kind) {
      BridgeLayerKind.audio ||
      BridgeLayerKind.bus ||
      BridgeLayerKind.camera ||
      BridgeLayerKind.nullLayer =>
        false,
      BridgeLayerKind.footage => switch (info.source) {
          ItemReference_Footage(:final field0) =>
            !audioOnly.contains(field0.internalid),
          _ => true,
        },
      _ => true,
    };
