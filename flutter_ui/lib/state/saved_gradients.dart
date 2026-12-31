import 'dart:convert';
import 'dart:io' hide Platform;

import 'package:lumit_flutter/panels/gradient_ramp.dart';
import 'package:lumit_flutter/state/platform.dart'
    if (dart.library.js_interop) 'package:lumit_flutter/state/platform_web.dart';

import '../l10n/strings.dart';
import 'workspace.dart';

abstract final class SavedGradients {
  static List<GradientRamp>? _list;

  static File storeFile() => File(
        '${Workspace.storeFile().parent.path}'
        '${Platform.pathSeparator}gradients.json',
      );

  static List<GradientRamp> get all => List.unmodifiable(_list ??= _read());

  static void reload() => _list = null;

  static void add(GradientRamp ramp) {
    final kept = _read(), text = jsonEncode(ramp.toJson());
    if (kept.every((g) => jsonEncode(g.toJson()) != text)) kept.add(ramp);
    _write(kept);
  }

  static void remove(GradientRamp ramp) {
    final text = jsonEncode(ramp.toJson());
    _write(_read()..removeWhere((g) => jsonEncode(g.toJson()) == text));
  }

  static List<GradientRamp> _read() {
    final file = storeFile();
    try {
      if (!file.existsSync()) return [];
      return [
        for (final entry in jsonDecode(file.readAsStringSync()) as List)
          if (GradientRamp.fromJson(entry) case final ramp?) ramp,
      ];
    } catch (_) {
      setAside(file, () => l10n.gradientsReset);
      return [];
    }
  }

  static void _write(List<GradientRamp> list) {
    _list = list;
    try {
      final file = storeFile();
      file.parent.createSync(recursive: true);
      writeWhole(
          file,
          jsonEncode([
            for (final g in list)
              {'name': jsonEncode(g.toJson()), ...g.toJson()},
          ]));
    } catch (_) {}
  }
}
