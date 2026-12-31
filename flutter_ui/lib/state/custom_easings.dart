// The user's own easing shapes: the ones they drew in the easing editor and
// kept (item R, docs/07 §5.4).
//
// In plain terms: the editor ships seven shapes. This is where the eighth one
// goes — the one somebody bent by hand and would like back tomorrow. A saved
// easing is a name and four numbers, nothing more, and applying one takes the
// same road a shipped preset takes.
//
// **It belongs to the person, not to the project.** A shape somebody likes is a
// working habit, like a favourite effect or a custom theme, and a project handed
// to somebody else has no business carrying the sender's collection of eases
// into their copy. So it lives beside the workspace store — the same folder the
// settings file and the project thumbnails are in, which means
// `Workspace.storeOverride` redirects it in a test for nothing. A file of its
// own rather than a key in the settings, because it is a list that grows on its
// own schedule and nothing else in the settings file wants to be rewritten when
// it does.

import 'dart:convert';
import 'dart:io' hide Platform;

import 'package:lumit_flutter/panels/easing_curve.dart';
import 'package:lumit_flutter/src/rust/api/effect/dynamic_side.dart';

import '../l10n/strings.dart';
import 'workspace.dart';
import 'package:lumit_flutter/state/platform.dart'
    if (dart.library.js_interop) 'package:lumit_flutter/state/platform_web.dart';

class SavedEasing {
  final String name;
  final EasingCurve curve;

  const SavedEasing(this.name, this.curve);

  Map<String, dynamic> toJson() => {
        'name': name,
        if (curve case DynamicEasingCurve(:final side))
          'dynamic': {
            'kind': side.kind.name,
            'direction': side.direction.name,
            'amplitude': side.amplitude,
            'period': side.period,
            'damping': side.damping,
          }
        else
          'curve': [curve.x1, curve.y1, curve.x2, curve.y2],
      };

  static String copyDynamic(DynamicEasingCurve curve) =>
      jsonEncode(SavedEasing('Lumit', curve).toJson());

  static DynamicEasingCurve? pasteDynamic(String text) {
    try {
      final json = jsonDecode(text);
      if (json is Map<String, dynamic>) {
        final parsed = fromJson(json)?.curve;
        if (parsed is DynamicEasingCurve) return parsed;
      }
    } on FormatException {
      return null;
    }
    return null;
  }

  static SavedEasing? fromJson(Map<String, dynamic> j) {
    final name = j['name'];
    final c = j['curve'];
    if (name is! String || name.isEmpty) return null;
    if (j['dynamic'] case final Map values) {
      final kind = BridgeDynamicKind.values.asNameMap()[values['kind']];
      final direction = BridgeEaseDirection.values.asNameMap()[values['direction']];
      final amplitude = values['amplitude'];
      final period = values['period'];
      final damping = values['damping'];
      if (kind == null || direction == null ||
          amplitude is! num || !amplitude.isFinite ||
          period is! num || !period.isFinite ||
          damping is! num || !damping.isFinite) {
        return null;
      }
      return SavedEasing(name, DynamicEasingCurve(BridgeDynamicSide(
        kind: kind, direction: direction, amplitude: amplitude.toDouble(),
        period: period.toDouble(), damping: damping.toDouble(),
      )));
    }
    if (c is! List || c.length != 4 || c.any((n) => n is! num)) return null;
    final n = c.cast<num>();
    return SavedEasing(
      name,
      EasingCurve(n[0].toDouble(), n[1].toDouble(), n[2].toDouble(),
          n[3].toDouble()),
    );
  }
}

/// The collection, read once and written on every change.
///
/// Static rather than a provided object because there is exactly one of it and
/// exactly one screen that shows it; the editor reads [all] when it is built
/// and rebuilds itself after each change it makes.
class CustomEasings {
  CustomEasings._();

  static List<SavedEasing> _list = [];
  static bool _loaded = false;

  /// `%APPDATA%\lumit\easings.json`, or the scratch folder in a test.
  static File storeFile() => File(
        '${Workspace.storeFile().parent.path}'
        '${Platform.pathSeparator}easings.json',
      );

  static List<SavedEasing> get all {
    if (!_loaded) reload();
    return List.unmodifiable(_list);
  }

  /// Read the file again — at first use, and in a test that has just pointed
  /// the store somewhere else.
  static void reload() {
    _loaded = true;
    _list = [];
    _readAgain();
  }

  static void _readAgain() {
    try {
      final f = storeFile();
      if (!f.existsSync()) return;
      _list = _parse(f.readAsStringSync());
    } catch (_) {
      setAside(storeFile(), () => l10n.easingsReset);
    }
  }

  /// Keep [curve] under [wanted], and return the name it landed under: two
  /// shapes cannot share a name, because the name is all there is to tell them
  /// apart in the row. Returns null when [wanted] is blank.
  static String? add(String wanted, EasingCurve curve) {
    _readAgain();
    final name = _free(wanted.trim());
    if (name == null) return null;
    _list = [..._list, SavedEasing(name, curve)];
    _write();
    return name;
  }

  /// Rename one, keeping its place in the row. Returns the name it now has, or
  /// null when [from] is not a saved shape or [to] is blank.
  static String? rename(String from, String to) {
    _readAgain();
    final at = _list.indexWhere((e) => e.name == from);
    if (at < 0) return null;
    final wanted = to.trim();
    if (wanted.isEmpty) return null;
    if (wanted == from) return from;
    final name = _free(wanted);
    if (name == null) return null;
    _list = [..._list]..[at] = SavedEasing(name, _list[at].curve);
    _write();
    return name;
  }

  static void delete(String name) {
    _readAgain();
    _list = [..._list.where((e) => e.name != name)];
    _write();
  }

  /// [wanted] when no saved shape holds it, else the same with a number after
  /// it; null when it is blank. The same rule custom themes follow, so
  /// saving twice in a row never quietly overwrites the first attempt.
  static String? _free(String wanted) {
    if (wanted.isEmpty) return null;
    var tried = wanted;
    for (var n = 2; _list.any((e) => e.name == tried); n++) {
      tried = '$wanted $n';
    }
    return tried;
  }

  static void exportTo(String path) => writeWhole(File(path), _encode());

  /// The shapes in the file at [path] kept after the ones already here, a
  /// clashing name numbered. Returns how many came in, none for a file that
  /// is not a collection.
  static int importFrom(String path) {
    _readAgain();
    List<SavedEasing> found;
    try {
      found = _parse(File(path).readAsStringSync());
    } catch (_) {
      return 0;
    }
    for (final e in found) {
      _list = [..._list, SavedEasing(_free(e.name)!, e.curve)];
    }
    if (found.isNotEmpty) _write();
    return found.length;
  }

  static List<SavedEasing> _parse(String text) {
    final j = jsonDecode(text);
    if (j is! List) return [];
    return [
      for (final entry in j)
        if (entry is Map) SavedEasing.fromJson(entry.cast<String, dynamic>()),
    ].whereType<SavedEasing>().toList();
  }

  static String _encode() => const JsonEncoder.withIndent('  ')
      .convert([for (final e in _list) e.toJson()]);

  static void _write() {
    try {
      final f = storeFile();
      f.parent.createSync(recursive: true);
      writeWhole(f, _encode());
    } catch (_) {
      // Persistence is best-effort; the session keeps working without it.
    }
  }
}
