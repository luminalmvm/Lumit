import 'dart:async';
import 'dart:math';

import 'package:flutter/foundation.dart';

import '../src/rust/api/composition.dart';
import '../src/rust/api/export.dart';
import '../src/rust/api/export/check.dart';
import '../src/rust/api/export/files.dart';
import '../src/rust/api/export/forecast.dart';
import '../src/rust/api/export/strip.dart';
import '../src/rust/api/layer.dart' show BridgeLayerKind;
import '../l10n/strings.dart';
import '../shell/export_dialog_frb.dart' 
    show exportEnding, exportFormatName, exportRate;
import 'app_state.dart';
import 'comp_time.dart' show regionsOf;
import 'preset_export.dart' show presetFor, rememberPreset;
import 'timecode.dart';

enum ExportSpan { workArea, wholeComp, edit, region, custom, regions }

typedef ExportDraft = ({
  BridgeExportSpec spec,
  BridgeExportSpec? base,
  String? path,
  Object? over,
  ExportSpan span,
  (int, int) range,
  int divisor,
  String on,
  bool stays,
});

typedef ExportJob = ({
  ExportGroup group,
  List<ExportFile> files,
  BridgeExportSpec spec,
  String path,
});

typedef _Render = (ExportJob, List<BridgeExportAlso>);

typedef _Slot = (ExportGroup, ExportFile, (String, int, int), String);

enum ExportStanding { waiting, paused, running, stopped, done }

bool exportHalted(BridgeExportQueueItem item) =>
    item.stopped != null &&
    (item.state is BridgeExportQueueState_Failed ||
        item.state is BridgeExportQueueState_Waiting && item.held);

bool exportIsStill(String codec) => codec.endsWith('_still');
bool exportIsStems(String codec) => codec.endsWith('_stems');
bool exportIsCaptions(String codec) => codec == 'srt' || codec == 'vtt';
bool exportIsSequence(String codec) =>
    codec == 'png' || codec == 'tiff' || codec == 'exr';
bool exportIsLone(String codec) =>
    exportIsStill(codec) || exportIsStems(codec) || exportIsCaptions(codec);

const String exportNameComp = '{comp}';

const List<String> exportNameTokens = [
  'comp',
  'preset',
  'date',
  'project',
  'size',
  'fps',
  'format',
  'version',
];

(int, int)? cutTo((int, int) range, int frames) {
  final (start, end) = (max(0, range.$1), min(frames, range.$2));
  return end > start ? (start, end) : null;
}

(int, int) rangeBy((int, int) range, int by) =>
    (range.$1 + by, range.$2 + by);

(int, int)? insideBy(
        (int, int)? inside, (int, int) range, int was, int now) =>
    now < was && range.$2 <= was ? range : inside;

ExportDraft draftBy(ExportDraft draft, int by) {
  if (by == 0) return draft;
  final spec = draft.spec;
  return (
    spec: spec.rangeStartFrame < 0 && spec.rangeEndFrame < 0
        ? spec
        : exportSpecOver(
            spec: spec,
            first: spec.rangeStartFrame + by,
            end: spec.rangeEndFrame + by),
    base: draft.base,
    path: draft.path,
    over: draft.over,
    span: draft.span,
    range: rangeBy(draft.range, by),
    divisor: draft.divisor,
    on: draft.on,
    stays: draft.stays,
  );
}

class ExportTiming {
  ExportTiming._(this.frames, this.automatic, this.editFrames, this.work,
      this.start, this.trimmed);

  factory ExportTiming.of(CompositionReference comp) {
    final frames = comp.durationFrames();
    final (automatic, edit) = comp.durationInfo();
    final area = comp.getWorkArea();
    (int, int)? work;
    if (area != null) {
      final first = comp.nearestFrameAtTime(time: area.inPoint);
      final last = comp.nearestFrameAtTime(time: area.outPoint);
      if (first < frames && last > first && last > 0) {
        final start = first.clamp(0, frames - 1);
        work = (start, last.clamp(start + 1, frames));
      }
    }
    final clock = comp.frameClock();
    return ExportTiming._(
        frames, automatic, edit, work, clock.startFrame, clock.trimmed);
  }

  final int frames;
  final bool automatic;
  final int editFrames;
  final (int, int)? work;
  final int start;
  final int trimmed;

  int get limit => editFrames > frames ? editFrames : frames;
}

class ExportFile {
  ExportFile({this.preset, this.codec, this.at, this.name = '', this.draft});

  final String? preset;
  final String? codec;
  final int? at;
  String name;
  ExportDraft? draft;

  List<String> lands = const [];
  BridgeExportFaults? faults;
  String? flag;
  int? bytes;
  bool under = false;
  double? seconds;
  List<int> jobs = const [];
  List<String> unfilled = const [];

  String get format => draft?.spec.codec ?? codec ?? '';

  ExportFile copy() => ExportFile(name: name, draft: draft, at: at);
}

class ExportGroup {
  ExportGroup(this.comp, this.files,
      {this.over = false, int? trimmed, int? frames})
      : _trimmed = trimmed,
        _frames = frames;

  final CompositionReference comp;
  final List<ExportFile> files;
  bool over;

  String name = '';
  int width = 0;
  int height = 0;
  double fps = 0;
  List<String> buses = const [];
  bool seeThrough = false;
  late ExportTiming timing;
  int? _trimmed;
  int? _frames;
  (int, int)? inside;

  void read() {
    final settings = comp.getSettings();
    final was = (width, height, fps);
    name = settings.name;
    width = settings.width;
    height = settings.height;
    fps = settings.fpsNum / settings.fpsDen;
    timing = ExportTiming.of(comp);
    final by = (_trimmed ?? timing.trimmed) - timing.trimmed;
    _trimmed = timing.trimmed;
    if (lead case final draft?) {
      final kept = insideBy(
          inside, draft.range, _frames ?? timing.frames, timing.frames);
      inside = kept == null ? null : rangeBy(kept, by);
    }
    _frames = timing.frames;
    for (final file in by == 0 ? const <ExportFile>[] : files) {
      if (file.draft case final draft?) file.draft = draftBy(draft, by);
    }
    if (was.$1 > 0 && was != (width, height, fps)) {
      for (final file in files) {
        if (file.draft case final draft?) file.draft = fittedTo(comp, draft);
      }
    }
    if (files.any((f) => exportIsStems(f.format))) buses = busesOf(comp);
  }

  static ExportDraft fittedTo(CompositionReference comp, ExportDraft draft) {
    final was = draft.base;
    final now = presetFor(comp, was?.preset ?? '');
    if (was == null || now == null) return draft;
    return (
      spec: exportSpecFitted(spec: draft.spec, was: was, now: now),
      base: now,
      path: draft.path,
      over: draft.over,
      span: draft.span,
      range: draft.range,
      divisor: draft.divisor,
      on: draft.on,
      stays: draft.stays,
    );
  }

  static List<String> busesOf(CompositionReference comp) => [
        for (final layer in comp.getLayers())
          if (layer.getInfo() case final info
              when info.kind == BridgeLayerKind.bus)
            info.name,
      ];

  ExportDraft? get lead => files.map((f) => f.draft).nonNulls.firstOrNull;

  ExportSpan get span => lead?.span ?? ExportSpan.wholeComp;

  (int, int) get range {
    final draft = lead;
    final limit = timing.limit;
    final whole = (0, timing.frames);
    return switch (span) {
      ExportSpan.workArea => timing.work ?? whole,
      ExportSpan.edit when timing.editFrames > 0 => (0, timing.editFrames),
      ExportSpan.custom || ExportSpan.region when draft != null =>
        cutTo(draft.range, draft.range == inside ? timing.frames : limit) ??
            whole,
      _ => whole,
    };
  }

  List<(String, int, int)> get spans {
    if (span == ExportSpan.regions) {
      final regions = [
        for (final (label, start, end) in regionsOf(comp))
          if (start < timing.limit) (label, start, end.clamp(0, timing.limit)),
      ];
      if (regions.isNotEmpty) return regions;
    }
    final (start, end) = range;
    return [('', start, end)];
  }

  List<(String, int, int)> spansOf(ExportFile file) {
    if (!exportIsStill(file.format)) return spans;
    final at = (file.draft?.spec.rangeStartFrame ?? file.at ?? 0)
        .clamp(0, timing.limit - 1);
    return [('', at, at + 1)];
  }

  int countOf(ExportFile file) =>
      spansOf(file).length *
      (exportIsStems(file.format) ? max(1, buses.length) : 1);

  (int, int) sizeOf(BridgeExportSpec spec) {
    final caps = exportFormatCaps(codec: spec.codec);
    int written(int side) => caps.video && !caps.anySize
        ? (side & ~1).clamp(2, 1 << 14)
        : side;
    if (spec.width > 0 && spec.height > 0) {
      return (written(spec.width), written(spec.height));
    }
    final crop = keptBy(spec);
    return (written(crop.width), written(crop.height));
  }

  BridgeCrop keptBy(BridgeExportSpec spec) =>
      exportCropFor(spec: spec, compWidth: width, compHeight: height);

  double rateOf(BridgeExportSpec spec) {
    final rate = spec.fps > 0 ? spec.fps : fps;
    final most = exportFormatCaps(codec: spec.codec).maxFps;
    return most > 0 && rate > most ? most.toDouble() : rate;
  }
}

class ExportList extends ChangeNotifier {
  ExportList(this.groups, {required this.app, this.folder = ''})
      : assert(groups.isNotEmpty) {
    for (final group in groups) {
      group.read();
    }
    open = groups.first.files.first;
  }

  factory ExportList.of(CompositionReference comp, LumitState app,
      {required String folder}) {
    final last = lastOf(comp);
    return ExportList(
      [
        last == null
            ? ExportGroup(comp, [ExportFile()])
            : _again(comp, last),
      ],
      app: app,
      folder: last?.folder ?? folder,
    );
  }

  static ExportGroup _again(
          CompositionReference comp, BridgeExportList last) =>
      ExportGroup(comp, _filesOf(comp, last),
          over: last.over,
          trimmed: last.trimmed,
          frames: last.frames > 0 ? last.frames : null);

  static List<ExportFile> _filesOf(
      CompositionReference comp, BridgeExportList last) {
    final span = ExportSpan.values.asNameMap()[last.span];
    final ranged = last.files.firstWhere((f) => !exportIsStill(f.spec.codec),
        orElse: () => last.files.first);
    return [
      for (final file in last.files)
        if (presetFor(comp, file.spec.preset) case final base)
        ExportFile(
          name: file.name,
          draft: (
            spec: base == null
                ? file.spec
                : exportSpecFitted(spec: file.spec, was: file.spec, now: base),
            base: base,
            path: null,
            over: null,
            span: span ?? ExportSpan.wholeComp,
            range: (ranged.spec.rangeStartFrame, ranged.spec.rangeEndFrame),
            divisor: 1,
            on: '',
            stays: false,
          ),
        ),
    ];
  }

  static BridgeExportList? lastOf(CompositionReference comp) {
    final last = comp.exportLast();
    return last == null || last.files.isEmpty ? null : last;
  }

  final List<ExportGroup> groups;
  final LumitState app;
  late ExportFile open;
  String folder;
  Object? asked;
  bool busy = false;

  bool _gone = false;
  bool _due = false;
  int _naming = 0;
  int _asking = 0;

  bool get settled => !_due && !busy && _asking == 0;

  Timer? _reckoning;
  int _reckoned = 0;

  List<ExportFile> get files => [for (final g in groups) ...g.files];

  ExportGroup get group => groupOf(open);

  ExportGroup groupOf(ExportFile file) =>
      groups.firstWhere((g) => g.files.contains(file),
          orElse: () => groups.first);

  bool front(CompositionReference comp) {
    final found = groups.where((g) => g.comp == comp).firstOrNull;
    if (found == null) return false;
    if (!found.files.contains(open)) open = found.files.first;
    return true;
  }

  void pick(ExportFile file) {
    if (busy || file == open) return;
    open = file;
    changed();
  }

  void take(ExportFile file, ExportDraft draft) {
    final of = groupOf(file);
    file.draft = draft;
    for (final other in files) {
      final had = other.draft;
      if (other == file || had == null) continue;
      final mine = of.files.contains(other);
      if (mine
          ? _shared(had) == _shared(draft)
          : had.on == draft.on && had.stays == draft.stays) {
        continue;
      }
      other.jobs = const [];
      other.draft = (
        spec: mine ? _withShared(draft, had.spec) : had.spec,
        base: had.base,
        path: null,
        over: null,
        span: mine ? draft.span : had.span,
        range: mine ? draft.range : had.range,
        divisor: had.divisor,
        on: draft.on,
        stays: draft.stays,
      );
    }
    changed();
  }

  static BridgeExportSpec _withShared(ExportDraft from, BridgeExportSpec onto) {
    final (first, end) = exportIsStill(onto.codec)
        ? (onto.rangeStartFrame, onto.rangeEndFrame)
        : from.range;
    return exportSpecOver(
        spec: exportSpecShared(from: from.spec, onto: onto),
        first: first,
        end: end);
  }

  ExportDraft joining(ExportFile file, ExportDraft fresh) {
    final lead = groupOf(file).lead;
    if (lead == null) return fresh;
    return (
      spec: _withShared(lead, fresh.spec),
      base: fresh.base,
      path: null,
      over: null,
      span: lead.span,
      range: lead.range,
      divisor: fresh.divisor,
      on: lead.on,
      stays: lead.stays,
    );
  }

  static Object _shared(ExportDraft draft) => (
        draft.span == ExportSpan.region ? ExportSpan.custom : draft.span,
        draft.on,
        draft.stays,
        draft.range,
        draft.spec.qualityDivisor,
        draft.spec.effects,
        draft.spec.honourSolo,
        draft.spec.renderGuides,
        draft.spec.useProxies,
        draft.spec.motionBlur,
        draft.spec.retimeBlend,
        draft.spec.makeANoise,
        draft.spec.openFolder,
      );

  void touched(ExportFile file) => file.jobs = const [];

  void moveTo(String to) {
    if (to == folder) return;
    folder = to;
    files.forEach(touched);
    changed();
  }

  void overwrite(ExportFile file, bool over) {
    final of = groupOf(file)..over = over;
    of.files.forEach(touched);
    changed();
  }

  void add(ExportFile file, {ExportFile? after, bool pick = true}) {
    final of = after == null ? group : groupOf(after);
    final at = after == null ? of.files.length : of.files.indexOf(after) + 1;
    of.files.insert(at, file);
    if (pick) open = file;
    changed();
  }

  String nameFor(String ending) {
    final taken = group.files.any((f) => f.name.isEmpty && endingOf(f) == ending);
    return taken ? '$usual {preset}' : '';
  }

  void duplicate(ExportFile file) => add(file.copy(), after: file);

  void moveUp(ExportFile file) {
    final of = groupOf(file).files;
    final at = of.indexOf(file);
    if (at < 1) return;
    of
      ..removeAt(at)
      ..insert(at - 1, file);
    changed();
  }

  bool get canRemove => files.length > 1;

  void remove(ExportFile file) {
    if (busy || !canRemove) return;
    final of = groupOf(file);
    final at = of.files.indexOf(file);
    of.files.removeAt(at);
    if (of.files.isEmpty) groups.remove(of);
    if (open == file) {
      open = of.files.isEmpty
          ? files.first
          : of.files[at.clamp(0, of.files.length - 1)];
    }
    changed();
  }

  void rename(ExportFile file, String name) {
    file.name = name;
    touched(file);
    changed();
  }

  bool holds(CompositionReference comp) => groups.any((g) => g.comp == comp);

  void addComp(CompositionReference comp, {ExportGroup? own}) {
    _read();
    if (front(comp)) return changed();
    if (own != null && own.lead == null) own = null;
    final last = own == null ? lastOf(comp) : null;
    final next = ExportGroup(
      comp,
      own != null
          ? [for (final file in own.files) _joined(file)]
          : last != null
          ? _filesOf(comp, last)
          : [
              for (final file in group.files)
                if (!exportIsLone(file.format) && file.draft != null)
                  ExportFile(
                    name: file.name.contains(exportNameComp) ? file.name : '',
                    draft: _elsewhere(file.draft!, group.comp, comp),
                  ),
            ],
      over: own?.over ?? last?.over ?? false,
      trimmed: last?.trimmed,
      frames: last != null && last.frames > 0 ? last.frames : null,
    )..read();
    if (next.files.isEmpty) next.files.add(ExportFile());
    groups.add(next);
    open = next.files.first;
    changed();
  }

  ExportFile _joined(ExportFile file) {
    final copy = file.copy();
    final (had, here) = (copy.draft, group.lead);
    if (had != null && here != null) {
      copy.draft = (
        spec: had.spec,
        base: had.base,
        path: null,
        over: null,
        span: had.span,
        range: had.range,
        divisor: had.divisor,
        on: here.on,
        stays: here.stays,
      );
    }
    return copy;
  }

  static ExportDraft _elsewhere(
      ExportDraft draft, CompositionReference from, CompositionReference comp) {
    final settings = comp.getSettings();
    final part = draft.divisor;
    final aim = _aimOf(from);
    final fitted = ExportGroup.fittedTo(comp, draft);
    return (
      spec: exportSpecElsewhere(
          spec: fitted.spec,
          width: part == 1 ? null : (settings.width / part).round(),
          height: part == 1 ? null : (settings.height / part).round(),
          loudness:
              draft.spec.loudness == aim ? _aimOf(comp) : draft.spec.loudness),
      base: fitted.base,
      path: null,
      over: null,
      span: ExportSpan.wholeComp,
      range: (0, comp.durationFrames()),
      divisor: part,
      on: draft.on,
      stays: draft.stays,
    );
  }

  static BridgeExportLoudness? _aimOf(CompositionReference comp) {
    final target = comp.loudnessTarget();
    return target == null
        ? null
        : BridgeExportLoudness(
            lufs: target.lufs, truePeakDb: target.truePeakDb);
  }

  void removeGroup(ExportGroup of) {
    if (busy || groups.length < 2) return;
    final held = of.files.contains(open);
    groups.remove(of);
    if (held) open = files.first;
    changed();
  }

  void changed() {
    if (_due || _gone) return;
    _due = true;
    scheduleMicrotask(() {
      _due = false;
      if (_gone) return;
      _read();
      notifyListeners();
      unawaited(_name());
      _reckon(const Duration(milliseconds: 700));
    });
  }

  final _deleted = <(int, ExportGroup)>[];

  void _read() {
    _usual = null;
    for (final (at, group) in _deleted.toList()) {
      if (!_reads(group)) continue;
      _deleted.remove((at, group));
      groups.insert(min(at, groups.length), group);
    }
    for (final (at, group) in groups.toList().indexed) {
      if (_reads(group)) continue;
      if (groups.length < 2) return;
      groups.remove(group);
      _deleted.insert(0, (at, group));
      if (!files.contains(open)) open = files.first;
    }
  }

  static bool _reads(ExportGroup group) {
    try {
      group.read();
      return true;
    } catch (_) {
      return false;
    }
  }

  String? _usual;

  String get usual => _usual ??= () {
        final template = exportDefaultsGet()
            .filenameTemplate
            .trim()
            .replaceFirst(RegExp(r'\.mp4$', caseSensitive: false), '');
        return template.isEmpty ? exportNameComp : template;
      }();

  String get _projectPath {
    try {
      return app.project?.path() ?? '';
    } catch (_) {
      return '';
    }
  }

  List<(String, String)> wordsOf(ExportFile file) {
    final of = groupOf(file);
    final spec = file.draft?.spec;
    final project = _projectPath.split(RegExp(r'[/\\]')).last;
    final (width, height) =
        spec == null ? (of.width, of.height) : of.sizeOf(spec);
    final preset = spec?.preset ?? '';
    return [
      ('comp', of.name),
      ('preset', preset.isEmpty ? 'export' : preset),
      ('project', project.replaceFirst(RegExp(r'\.lum$'), '')),
      ('size', '${width}x$height'),
      ('fps', exportRate(spec == null ? of.fps : of.rateOf(spec))),
      ('format', exportFormatName(file.format)),
    ];
  }

  String endingOf(ExportFile file) => exportEnding(file.format);

  String stemOf(ExportFile file) => exportNameFilled(
      name: file.name.isEmpty ? usual : file.name, words: wordsOf(file));

  String _after(ExportGroup of, ExportFile file, (String, int, int) span) {
    final (label, start, _) = span;
    if (exportIsStill(file.format)) {
      final at = timecodeOfRate(
          start + of.comp.frameAtTime(time: of.comp.getStartTimecode()),
          (of.fps * 1000).round(),
          1000);
      return ' - ${at.replaceAll(RegExp('[:;]'), '.')}';
    }
    return label.isEmpty ? '' : ' - ${label.replaceAll(_unwritable, '_')}';
  }

  static final _unwritable = RegExp(r'[\\/:*?"<>|\x00-\x1f]');

  String wanted(ExportFile file) {
    final of = groupOf(file);
    final after = _after(of, file, of.spansOf(file).first);
    final name = '${stemOf(file)}$after.${endingOf(file)}';
    if (folder.isEmpty) return name;
    if (folder.endsWith('/') || folder.endsWith('\\')) return '$folder$name';
    return '$folder${folder.contains('\\') ? '\\' : '/'}$name';
  }

  Future<List<_Slot>> _place(Iterable<ExportFile> which) async {
    final slots = [
      for (final of in groups)
        for (final file in of.files)
          if (file.draft != null)
            for (final (at, span) in of.spansOf(file).indexed)
              if (which.contains(file))
                (of, file, span, '')
              else if (file.lands.elementAtOrNull(at) case final landed?)
                (of, file, span, landed),
    ];
    final paths = await exportNames(files: [
      for (final (of, file, span, landed) in slots)
        BridgeExportName(
          folder: folder,
          name: file.name.isEmpty ? usual : file.name,
          words: wordsOf(file),
          after: _after(of, file, span),
          codec: file.format,
          captions: file.draft!.spec.captions,
          stems: exportIsStems(file.format) ? of.buses : const [],
          over: of.over,
          landed: landed,
        ),
    ]);
    return [
      for (final (i, (of, file, span, landed)) in slots.indexed)
        if (landed.isEmpty) (of, file, span, paths[i]),
    ];
  }

  bool _land(List<_Slot> slots) {
    final found = <ExportFile, List<String>>{};
    for (final (_, file, _, path) in slots) {
      (found[file] ??= []).add(path);
    }
    var moved = false;
    for (final MapEntry(key: file, value: lands) in found.entries) {
      if (listEquals(file.lands, lands)) continue;
      file.lands = lands;
      moved = true;
    }
    return moved;
  }

  Future<void> _name() async {
    final asked = ++_naming;
    _asking++;
    try {
      final slots = await _place(todo(rows));
      if (_gone || asked != _naming) return;
      _renders = _rendersOf(slots);
      if (_renders.any((render) => render.$2.isNotEmpty)) {
        _reckon(const Duration(milliseconds: 700));
      }
      if (_land(slots)) notifyListeners();
    } catch (_) {
      return;
    } finally {
      _asking--;
    }
    _checking?.cancel();
    if (_watchers < 1) return;
    _checking =
        Timer(const Duration(milliseconds: 150), () => _checkAll(asked));
  }

  Timer? _checking;

  Future<void> _checkAll(int asked) async {
    _asking++;
    await _look(asked).whenComplete(() => _asking--);
  }

  Future<void> _look(int asked) async {
    for (final of in groups.toList()) {
      for (final file in of.files.toList()) {
        final draft = file.draft;
        if (draft == null) continue;
        try {
          final path = of.over ? file.lands.firstOrNull : null;
          file.faults = await of.comp
              .exportFaults(spec: draft.spec, path: path ?? wanted(file));
        } catch (_) {
          continue;
        }
        if (_gone || asked != _naming) return;
        file.flag = _flagOf(of, file, draft.spec);
      }
    }
    if (!_gone) notifyListeners();
  }

  String? _flagOf(
      ExportGroup of, ExportFile file, BridgeExportSpec spec) {
    final found = file.faults;
    if (found == null || exportIsCaptions(spec.codec)) return null;
    final caps = exportFormatCaps(codec: spec.codec);
    final pictures = caps.depths.isNotEmpty;
    final name = file.lands.firstOrNull?.split(RegExp(r'[/\\]')).last ?? '';
    if (found.missing.isNotEmpty) {
      return l10n.exportCheckMissing(found.missing.length, found.missingName);
    }
    if (found.solo > 0) return l10n.exportCheckSolo(found.solo);
    if (pictures && !spec.effects) return l10n.exportCheckEffects;
    if (found.muted.isNotEmpty) return l10n.exportCheckMuted;
    if (pictures && of.seeThrough && !spec.alphaChannel) {
      return l10n.exportCheckAlpha(name);
    }
    final there = found.there;
    return there != null && of.over && !found.own && standing(file, rows) == null
        ? l10n.exportCheckOverwrites(there)
        : null;
  }

  void _reckon(Duration after) {
    _reckoning?.cancel();
    final asked = ++_reckoned;
    cancelExportForecast();
    BridgeExportSpec? next;
    CompositionReference? of;
    (BridgeExportSpec, CompositionReference)? rough;
    var found = false;
    final few = count <= _mostSampled;
    for (final group in groups) {
      for (final file in group.files) {
        final draft = file.draft;
        if (draft == null) continue;
        final (bytes, seconds) = (file.bytes, file.seconds);
        file
          ..bytes = null
          ..seconds = null
          ..under = false;
        final flat = _flatBytes(group, file);
        if (flat != null) {
          file.bytes = flat;
        } else if (few &&
            (draft.on.isEmpty && !kIsWeb && !exportIsLone(file.format) ||
                exportIsStill(file.format))) {
          var (size, time) = (0, 0.0);
          var (sized, timed) = (true, true);
          for (final (_, start, end) in group.spansOf(file)) {
            final spec =
                exportSpecOver(spec: draft.spec, first: start, end: end);
            BridgeExportForecast? known;
            try {
              known = group.comp.exportForecastKnown(spec: spec);
            } catch (_) {
              (sized, timed) = (false, false);
              continue;
            }
            if (known == null) {
              (sized, timed) = (false, false);
              if (next == null || file == open) (next, of) = (spec, group.comp);
              if (file == open) break;
              continue;
            }
            if (known.rough && (rough == null || file == open)) {
              rough = (spec, group.comp);
            }
            file.under |= known.under;
            known.bytes == null ? sized = false : size += known.bytes!.toInt();
            known.seconds == null ? timed = false : time += known.seconds!;
          }
          if (sized) file.bytes = size;
          if (timed) file.seconds = time;
        }
        found |= bytes != file.bytes || seconds != file.seconds;
      }
    }
    final together = _together;
    _together = {};
    for (final (job, also) in few ? _renders : const <_Render>[]) {
      if (also.isEmpty || next != null) continue;
      final spec = _sharing(job, also);
      try {
        final known = job.group.comp.exportForecastKnown(spec: spec);
        if (known == null) (next, of) = (spec, job.group.comp);
        if (known?.seconds case final took?) _together[job.path] = took;
      } catch (_) {}
    }
    found |= !mapEquals(together, _together);
    if (found) notifyListeners();
    if (next == null && rough != null) (next, of) = rough;
    if (next case final spec? when _watchers > 0) {
      final comp = of!;
      _reckoning = Timer(after, () async {
        BridgeExportForecast? got;
        try {
          got = await comp.exportForecast(spec: spec);
        } catch (_) {
          return;
        }
        if (_gone || asked != _reckoned) return;
        _reckon(got == null ? const Duration(seconds: 2) : Duration.zero);
      });
    }
  }

  static const _mostSampled = 64;

  int _watchers = 0;

  void watch() {
    _watchers++;
    changed();
  }

  void release() {
    _watchers--;
    if (_watchers > 0) return;
    _reckoning?.cancel();
    _checking?.cancel();
    cancelExportForecast();
  }

  int? _flatBytes(ExportGroup of, ExportFile file) {
    final spec = file.draft!.spec;
    final caps = exportFormatCaps(codec: spec.codec);
    if (caps.video || !caps.audio || of.fps <= 0) return null;
    final frames =
        of.spansOf(file).fold(0, (sum, span) => sum + span.$3 - span.$2);
    final rate = caps.audioBitRate
        ? spec.audioBitRate.toInt()
        : (spec.audioRate == 0 ? 48000 : spec.audioRate) *
            (spec.audioDepth == 0 ? 16 : spec.audioDepth) *
            (spec.audioChannels == 1 ? 1 : 2);
    final many = exportIsStems(spec.codec) ? of.buses.length : 1;
    return (rate * many * frames / of.fps / 8).round();
  }

  int get count => files.fold(0, (sum, f) => sum + groupOf(f).countOf(f));

  int? get bytes => sizeOf(files);

  int? sizeOf(Iterable<ExportFile> which) =>
      which.isEmpty || which.any((f) => f.bytes == null && !_weightless(f))
          ? null
          : which.fold<int>(0, (sum, f) => sum + (f.bytes ?? 0));

  static bool _weightless(ExportFile file) => exportIsCaptions(file.format);

  List<BridgeExportQueueItem> rows = const [];
  (ExportJob, int)? _coming;

  void expect(ExportJob job) => _coming =
      (job, exportQueueList().fold(-1, (most, row) => max(most, row.id)));

  void saw(List<BridgeExportQueueItem> now) {
    final before = (todo(rows), _unfinished(rows));
    rows = now;
    if (_coming case (final job, final after)?) {
      final row = now
          .where((r) => r.id > after && r.path == job.path)
          .firstOrNull;
      if (row != null) {
        _coming = null;
        sent(job, row.id);
      }
    }
    if (!listEquals(before.$1, todo(rows)) ||
        !listEquals(before.$2, _unfinished(rows))) {
      changed();
    }
  }

  static List<String> _unfinished(List<BridgeExportQueueItem> rows) => [
        for (final row in rows)
          if (row.state
              case BridgeExportQueueState_Waiting() ||
                  BridgeExportQueueState_Running())
            row.path,
      ];

  List<ExportFile> todo(List<BridgeExportQueueItem> rows) =>
      files.where((f) => standing(f, rows) == null).toList();

  List<BridgeExportQueueItem> rowsOf(
          ExportFile file, List<BridgeExportQueueItem> rows) =>
      [
        for (final row in rows)
          if (file.jobs.contains(row.id)) row,
      ];

  ExportStanding? standing(ExportFile file, List<BridgeExportQueueItem> rows) {
    final mine = rowsOf(file, rows);
    if (mine.isEmpty || mine.length < file.jobs.length) return null;
    if (mine.any((r) =>
        r.facts.edited || r.facts.missing ||
        r.state is BridgeExportQueueState_Failed && r.stopped == null)) {
      return null;
    }
    bool any(bool Function(BridgeExportQueueItem) test) => mine.any(test);
    if (any((r) => r.state is BridgeExportQueueState_Running && r.held)) {
      return ExportStanding.paused;
    }
    if (any((r) => r.state is BridgeExportQueueState_Running)) {
      return ExportStanding.running;
    }
    if (any(exportHalted)) return ExportStanding.stopped;
    return any((r) => r.state is BridgeExportQueueState_Waiting)
        ? ExportStanding.waiting
        : ExportStanding.done;
  }

  double partOf(ExportFile file, List<BridgeExportQueueItem> rows) {
    final mine = rowsOf(file, rows);
    if (mine.isEmpty) return 0;
    final done = mine.fold(
        0.0,
        (sum, row) =>
            sum +
            switch (row.state) {
              BridgeExportQueueState_Done() => 1,
              BridgeExportQueueState_Running(:final frame, :final total)
                  when total > 0 =>
                (frame / total).clamp(0, 1),
              _ => 0,
            });
    return done / mine.length;
  }

  static BridgeExportSpec _sharing(ExportJob job, List<BridgeExportAlso> also) =>
      exportSpecJob(
          spec: job.spec, also: also, makeANoise: false, openFolder: false);

  double? get seconds {
    var sum = 0.0;
    for (final (job, also) in _renders) {
      if (also.isNotEmpty) {
        final took = _together[job.path];
        if (took == null) return null;
        sum += took;
        continue;
      }
      var most = 0.0;
      for (final file in job.files) {
        if (_weightless(file)) continue;
        final took = file.seconds ?? (file.bytes == null ? null : 0.0);
        if (took == null) return null;
        most = max(most, took / job.group.spansOf(file).length);
      }
      sum += most;
    }
    return sum;
  }

  Map<String, double> _together = {};
  List<_Render> _renders = const [];

  List<_Render> _rendersOf(List<_Slot> slots) {
    final left = [
      for (final (of, file, (_, start, end), path) in slots)
        (
          group: of,
          file: file,
          span: (start, end),
          spec: exportSpecOver(
              spec: file.draft!.spec, first: start, end: end),
          path: path,
        ),
    ];
    final renders = <_Render>[];
    while (left.isNotEmpty) {
      final lead = left.removeAt(0);
      final near = lead.file.draft!.on.isNotEmpty
          ? <int>[]
          : [
              for (final (at, other) in left.indexed)
                if (other.group == lead.group &&
                    other.span == lead.span &&
                    !exportIsLone(other.spec.codec) &&
                    _suffix(lead.path, other.path) != null)
                  at,
            ];
      final alike = near.isEmpty || exportIsLone(lead.spec.codec)
          ? const <bool>[]
          : lead.group.comp.exportFromOneRender(
              lead: lead.spec, others: [for (final at in near) left[at].spec]);
      final along = [
        for (final (i, yes) in alike.indexed)
          if (yes) left[near[i]],
      ].take(_mostAlong).toList();
      left.removeWhere(along.contains);
      renders.add((
        (
          group: lead.group,
          files: [lead.file, for (final other in along) other.file],
          spec: lead.spec,
          path: lead.path,
        ),
        [
          for (final other in along)
            BridgeExportAlso(
                codec: other.spec.codec,
                suffix: _suffix(lead.path, other.path)!,
                spec: other.spec),
        ],
      ));
    }
    return renders;
  }

  Future<List<ExportJob>> jobsFor(Iterable<ExportFile> which) async {
    _read();
    which.forEach(touched);
    _coming = null;
    final slots = await _place(which);
    _land(slots);
    final jobs = [
      for (final (job, also) in _rendersOf(slots)) ...[
        (job, also),
        for (final (_, file, (_, start, end), path) in slots)
          if (job.files.skip(1).contains(file) &&
              job.spec.rangeStartFrame == start &&
              job.spec.rangeEndFrame == end)
            if (exportSpecCaptions(spec: file.draft!.spec) case final spec?)
              (
                (
                  group: job.group,
                  files: [file],
                  spec: exportSpecOver(spec: spec, first: start, end: end),
                  path: '${_stem(path)}.${spec.codec}',
                ),
                const <BridgeExportAlso>[],
              ),
      ],
    ];
    bool some(bool Function(BridgeExportSpec) test) =>
        jobs.any((job) => test(job.$1.spec));
    final noise = some((spec) => spec.makeANoise);
    final reveal = some((spec) => spec.openFolder);
    return [
      for (final (at, (job, also)) in jobs.indexed)
        (
          group: job.group,
          files: job.files,
          spec: exportSpecJob(
              spec: job.spec,
              also: also,
              makeANoise: noise && at == jobs.length - 1,
              openFolder: reveal && at == jobs.length - 1),
          path: job.path,
        ),
    ];
  }

  static const _mostAlong = 3;

  static String _stem(String path) =>
      path.replaceFirst(RegExp(r'\.[^./\\]+$'), '');

  static String? _suffix(String lead, String other) {
    final (of, to) = (_stem(lead), _stem(other));
    if (!to.startsWith(of)) return null;
    final suffix = to.substring(of.length);
    return suffix.contains(_unwritable) ? null : suffix;
  }

  void sent(ExportJob job, int id) {
    for (final file in job.files) {
      file.jobs = [...file.jobs, id];
    }
  }

  void keepLast(Iterable<ExportFile> which) {
    for (final of in groups) {
      if (!of.files.any(which.contains)) continue;
      unawaited(of.comp.keepExportList(
        list: BridgeExportList(
          files: [
            for (final file in of.files)
              if (file.draft case final draft?)
                BridgeExportFile(name: file.name, spec: draft.spec),
          ],
          folder: folder,
          span: of.span.name,
          trimmed: of.timing.trimmed,
          frames: of.timing.frames,
          over: of.over,
        ),
      ));
    }
  }

  void remember(Iterable<ExportFile> which) {
    final went = which.where((f) => f.draft != null && !exportIsLone(f.format));
    if (went.isEmpty) return;
    final file = went.contains(open) ? open : went.last;
    final draft = file.draft!;
    unawaited(rememberPreset(groupOf(file).comp, draft.spec,
        base: draft.base?.preset, resolution: draft.divisor));
  }

  @override
  void dispose() {
    _gone = true;
    _reckoning?.cancel();
    _checking?.cancel();
    super.dispose();
  }
}
