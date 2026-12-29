import 'package:lumit_flutter/src/rust/api/export.dart';

import '../l10n/strings.dart';

const Map<String, String> _alsoFound = {
  'ProRes 422 HQ': 'master mov archive 10 bit intermediate',
  'Transparent': 'alpha mov',
  'PNG images': 'sequence still alpha transparent',
  'OpenEXR images': 'exr sequence vfx compositing alpha transparent',
  'Sound only': 'audio music mp3 m4a',
  'YouTube': 'mp4 h.264 h264 1080p 1440p shorts x twitter discord email gmail '
      'whatsapp facebook linkedin reddit bluesky vimeo website client video',
  'YouTube 4K': 'mp4 h.264 h264 2160p uhd',
  'Vertical': 'mp4 h.264 h264 tiktok reels shorts instagram youtube 9:16 '
      '1080x1920 snapchat stories phone',
  'GIF': 'loop animated giphy sticker',
  'Stream overlay': 'obs twitch alert alpha transparent vp9',
  'LED wall': 'mov media server vj projection stage screen',
};

extension ExportPresets on List<BridgeExportPresetEntry> {
  BridgeExportPresetEntry? _named(String? name) =>
      where((p) => p.name == name).firstOrNull;

  bool owns(String name) => _named(name)?.group == BridgePresetGroup.own;

  String? reason(String? name, {bool silent = false}) {
    final preset = _named(name);
    return preset != null && (preset.silent || silent && preset.soundOnly)
        ? l10n.exportPresetNoSound
        : null;
  }

  String? heading(String? name) => switch (_named(name)?.group) {
        BridgePresetGroup.own => l10n.exportPresetsOwn,
        BridgePresetGroup.older => l10n.exportPresetsOlder,
        BridgePresetGroup.edit => l10n.exportPresetsEdit,
        BridgePresetGroup.post => l10n.exportPresetsPost,
        BridgePresetGroup.live => l10n.exportPresetsLive,
        null => null,
      };

  String words(String? name) => '${beside(name) ?? ''} ${_alsoFound[name] ?? ''}';

  String? beside(String? name) => switch (_named(name)) {
        final p? when p.silent => l10n.exportPresetNoSound,
        final p? when p.note.isNotEmpty => p.note,
        final p? when p.width > 0 =>
          l10n.exportReadingSize('${p.width}', '${p.height}'),
        _ => null,
      };
}
