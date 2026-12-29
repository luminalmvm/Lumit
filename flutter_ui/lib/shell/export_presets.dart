import 'package:lumit_flutter/src/rust/api/export.dart';

import '../l10n/strings.dart';

extension ExportPresets on List<BridgeExportPresetEntry> {
  BridgeExportPresetEntry? _named(String? name) =>
      where((p) => p.name == name).firstOrNull;

  bool owns(String name) => _named(name)?.group == BridgePresetGroup.own;

  bool soundOnly(String name) => _named(name)?.soundOnly ?? false;

  String? heading(String? name) => switch (_named(name)?.group) {
        BridgePresetGroup.own => l10n.exportPresetsOwn,
        BridgePresetGroup.older => l10n.exportPresetsOlder,
        BridgePresetGroup.edit => l10n.exportPresetsEdit,
        BridgePresetGroup.post => l10n.exportPresetsPost,
        BridgePresetGroup.live => l10n.exportPresetsLive,
        null => null,
      };

  String? beside(String? name) => switch (_named(name)) {
        final p? when p.note.isNotEmpty => p.note,
        final p? when p.width > 0 =>
          l10n.exportReadingSize('${p.width}', '${p.height}'),
        _ => null,
      };
}
