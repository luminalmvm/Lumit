import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/cut.dart' show BridgeCutResult;
import 'package:lumit_flutter/src/rust/api/effect.dart' show BridgeRational;
import 'package:lumit_flutter/src/rust/api/footage.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/src/rust/api/project.dart' show ProjectReference;
import 'package:lumit_flutter/src/rust/api/project_item.dart';
import 'package:provider/provider.dart';
import 'package:uuid/uuid.dart';

import '../l10n/strings.dart';
import '../shell/lottie_import_frb.dart';
import '../shell/model_settings_dialog.dart'
    show modelLightNames, showDroppedModelSettingsFrb;
import '../state/file_dialogs.dart';
import '../state/platform.dart'
    if (dart.library.js_interop) '../state/platform_web.dart';
import 'layer_fold_frb.dart' show startLayersAt;
import 'project_panel_frb.dart' show importDroppedPaths;

typedef FootageDrop = (FootageReference, BridgeMediaInfo);

typedef CutPlaced = ({
  BridgeCutResult result,
  bool placed,
  LayerReference? onto,
  int frame,
});

CutPlaced cutPlaceFootage(
  LumitUiState ui,
  CompositionReference comp,
  List<FootageDrop> drops, {
  required LayerReference? target,
  required int frame,
  bool across = false,
}) {
  var onto = across ? null : target;
  var at = frame;
  var result = BridgeCutResult.nothing;
  var placed = false;
  for (final (f, facts) in drops) {
    final length = facts.duration.num > 0 && facts.duration.den > 0
        ? facts.duration
        : const BridgeRational(num: 5, den: 1);
    BridgeFootageTrim? trim;
    if (LumitUiState.framesOf(facts) > 1) {
      try {
        trim = f.trim();
      } catch (_) {}
    }
    final start = trim?.trimIn ?? const BridgeRational(num: 0, den: 1);
    final end = trim?.trimOut ?? length;
    try {
      result = comp.cutPlace(
        target: onto,
        footage: f,
        sourceIn: start,
        sourceOut: end,
        atFrame: at,
        insert: false,
        linked: ui.cutLinked.value,
        withPicture: ui.workspace.interface.cutSoundWithPicture,
        arrival: ui.streamsArrival,
      );
    } catch (_) {
      result = BridgeCutResult.nothing;
    }
    if (result != BridgeCutResult.done) break;
    placed = true;
    if (across) continue;
    if (onto == null && facts.videoCodec != null) {
      onto = comp.getLayers().firstOrNull;
    }
    at += ((end.num / end.den - start.num / start.den) * comp.fps()).round();
  }
  return (result: result, placed: placed, onto: onto, frame: at);
}

Future<void> insertFootage(
  BuildContext context,
  LumitUiState ui,
  CompositionReference comp, {
  required int frame,
  required bool cut,
  int? row,
  LayerReference? track,
  bool soundTrack = false,
  Future<List<String>> Function()? picker,
}) async {
  final app = Provider.of<LumitState>(context, listen: false);
  final project = app.project;
  if (project == null) return;
  final picked = await (picker ?? pickFootage)();
  if (picked.isEmpty || !context.mounted || app.project != project) return;

  final before = <UuidValue>{};
  final known = <String, FootageReference>{};
  for (final item in _items(project.getItems())) {
    before.add(_idOf(item));
    if (item case ItemReference_Footage(:final field0)) {
      known.putIfAbsent(_pathKey(field0.filePath()), () => field0);
    }
  }
  final wanted = [
    for (final path in picked)
      if (_layered(path) || !known.containsKey(_pathKey(path))) path,
  ];

  final placed = <LayerReference>[];
  BridgeCutResult? refused;
  project.beginUndoGroup();
  final release = app.holdHistory();
  try {
    if (wanted.isNotEmpty) {
      final rest = await importLottieFrb(context, app, wanted, front: false);
      if (app.project != project) return;
      if (rest.isNotEmpty && !await importDroppedPaths(app, rest)) {
        known.clear();
      }
      if (app.project != project) return;
    }
    final added = [
      for (final item in _items(project.getItems()))
        if (!before.contains(_idOf(item)) && !item.isUsed()) item,
    ];
    final comps = [
      for (final item in added)
        if (item case ItemReference_Composition(:final field0)) field0,
    ];
    final fresh = {
      for (final item in added)
        if (item case ItemReference_Footage(:final field0))
          _pathKey(field0.filePath()): field0,
    };
    final runs = _runsAmong({...known, ...fresh});
    final footage = <FootageReference>[];
    for (final path in picked) {
      final key = _pathKey(path);
      final found = fresh[key] ??
          (_layered(path) ? null : known[key] ?? _runHolding(path, runs));
      if (found != null && !footage.contains(found)) footage.add(found);
    }

    final drops = <FootageDrop>[];
    final models = <FootageReference>[];
    app.busy.value = l10n.importingFiles(footage.length);
    try {
      for (final f in [...footage]) {
        if (f.isModel()) {
          models.add(f);
          continue;
        }
        BridgeMediaInfo? facts;
        try {
          facts = ui.itemFacts(f) ?? await f.mediaInfo();
        } catch (_) {}
        if (facts != null &&
            (facts.audioCodec != null ||
                (facts.videoCodec != null && facts.width > 0))) {
          drops.add((f, facts));
          continue;
        }
        footage.remove(f);
        app.postNotice(l10n.couldNotOpen(f.filePath()), error: true);
      }
    } finally {
      app.busy.value = null;
    }
    if (app.project != project) return;

    List<LayerReference> layers(List<FootageReference> of) => of.isEmpty
        ? const []
        : comp.addFootageLayers(
            footage: of,
            asSequence: ui.workspace.interface.videoAsSequenceLayer,
            row: row,
            arrival: ui.streamsArrival,
            endToEnd: true,
            lightNames: modelLightNames(),
            startFrame: frame);
    try {
      if (cut) {
        final picture = drops.any((d) => d.$2.videoCodec != null);
        var at = (
          result: BridgeCutResult.done,
          placed: false,
          onto: soundTrack && picture ? null : track,
          frame: frame,
        );
        if (drops.isNotEmpty) {
          at = cutPlaceFootage(ui, comp, drops, target: at.onto, frame: frame);
        }
        var result = at.result;
        var onto = soundTrack && !picture ? null : at.onto;
        var next = at.frame;
        for (final made in comps) {
          if (result != BridgeCutResult.done) break;
          result = comp.cutPlaceComp(target: onto, comp: made, atFrame: next);
          onto ??= comp.getLayers().firstOrNull;
          next += (made.durationFrames() / made.fps() * comp.fps()).round();
        }
        if (result != BridgeCutResult.done) refused = result;
        placed.addAll(layers(models));
      } else {
        placed.addAll(layers(footage));
        for (final made in comps) {
          final layer = comp.addPrecompLayer(comp: made, row: row);
          startLayersAt(comp, [layer], frame);
          placed.add(layer);
        }
      }
    } catch (_) {}
  } finally {
    try {
      project.endUndoGroup();
    } catch (_) {}
    release();
  }
  if (refused case final why?) ui.reportCut(why);
  app.notifyDocumentChanged();
  ui.model.refresh();
  if (placed.isEmpty || ui.selectedComp != comp) return;
  ui.setSelection(placed);
  if (context.mounted) await showDroppedModelSettingsFrb(context, placed);
}

Iterable<ItemReference> _items(List<ItemReference> items) sync* {
  for (final item in items) {
    yield item;
    if (item case ItemReference_Folder(:final field0)) {
      yield* _items(field0.getChildren());
    }
  }
}

UuidValue _idOf(ItemReference item) => switch (item) {
      ItemReference_Footage(:final field0) => field0.internalid,
      ItemReference_Solid(:final field0) => field0.internalid,
      ItemReference_Composition(:final field0) => field0.internalid,
      ItemReference_Folder(:final field0) => field0.internalid,
    };

String _pathKey(String path) =>
    Platform.isWindows ? path.replaceAll('/', r'\').toLowerCase() : path;

bool _layered(String path) =>
    const {'psd', 'psb', 'ai'}.contains(path.split('.').last.toLowerCase());

typedef _Runs = Map<String, List<(int, FootageReference)>>;

_Runs _runsAmong(Map<String, FootageReference> footage) {
  final runs = <String, List<(int, FootageReference)>>{};
  for (final MapEntry(key: path, value: f) in footage.entries) {
    final first = _numbered(path);
    if (first == null || f.sequenceRate() == null) continue;
    (runs[first.name] ??= []).add((first.number, f));
  }
  return runs;
}

FootageReference? runInProject(ProjectReference project, String path) =>
    _runHolding(
        path,
        _runsAmong({
          for (final item in _items(project.getItems()))
            if (item case ItemReference_Footage(:final field0))
              _pathKey(field0.filePath()): field0,
        }));

FootageReference? _runHolding(String path, _Runs runs) {
  final still = _numbered(path);
  if (still == null) return null;
  FootageReference? best;
  var from = -1;
  for (final (first, f)
      in runs[still.name] ?? const <(int, FootageReference)>[]) {
    if (first > still.number || first <= from) continue;
    best = f;
    from = first;
  }
  return best;
}

({String name, int number})? _numbered(String path) {
  final key = _pathKey(path);
  final start = key.lastIndexOf(RegExp(r'[/\\]')) + 1;
  final dot = key.lastIndexOf('.');
  final stem = key.substring(start, dot < start ? key.length : dot);
  Match? digits;
  for (final m in RegExp(r'\d+').allMatches(stem)) {
    if (digits == null || m[0]!.length >= digits[0]!.length) digits = m;
  }
  final number = digits == null ? null : int.tryParse(digits[0]!);
  if (digits == null || number == null) return null;
  return (
    name: key.replaceRange(
        start + digits.start, start + digits.end, '#' * digits[0]!.length),
    number: number,
  );
}
