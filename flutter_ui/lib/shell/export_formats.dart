
part of 'export_dialog_frb.dart';

class _Format {
  final String key;
  final String label;
  final String extension;
  final String pickerLabel;
  final ExportOutputType type;
  const _Format(
      this.key, this.label, this.extension, this.pickerLabel, this.type);
}

/// The formats on offer. The browser build offers those its page has an
/// encoder for, and a browser with none still opens the dialog, on a format
/// the engine then refuses.
List<_Format> get _formats {
  if (!kIsWeb) return _desktopFormats;
  final offered = [
    for (final f in [..._desktopFormats, ..._webFormats])
      if (_offered.contains(f.key)) f,
  ];
  return offered.isEmpty ? _desktopFormats.take(1).toList() : offered;
}

/// The keys the page can write, asked once rather than on each rebuild.
final Set<String> _offered = {
  for (final f in [..._desktopFormats, ..._webFormats])
    if (exportFormatCaps(codec: f.key).video) f.key,
};

/// The browser build writes AV1 as well as VP9. It has no Save dialogue of
/// its own to name the type in, so the label stands in.
List<_Format> get _webFormats => [
      _Format('av1', l10n.formatAv1, 'webm', l10n.formatAv1,
          ExportOutputType.video),
    ];

/// H.264 first because it is the delivery default; the sequences and the
/// sound-only containers after it, because they are the specialist choices.
List<_Format> get _desktopFormats => [
      _Format('h264', l10n.formatH264, 'mp4', l10n.formatMp4Picker,
          ExportOutputType.video),
      _Format('hevc', l10n.formatHevc, 'mp4', l10n.formatMp4Picker,
          ExportOutputType.video),
      _Format('prores_proxy', l10n.formatProRes422Proxy, 'mov',
          l10n.formatMovPicker, ExportOutputType.video),
      _Format('prores_lt', l10n.formatProRes422Lt, 'mov',
          l10n.formatMovPicker, ExportOutputType.video),
      _Format('prores_422', l10n.formatProRes422, 'mov',
          l10n.formatMovPicker, ExportOutputType.video),
      _Format('prores_hq', l10n.formatProRes422Hq, 'mov',
          l10n.formatMovPicker, ExportOutputType.video),
      _Format('prores_4444', l10n.formatProRes4444, 'mov',
          l10n.formatMovPicker, ExportOutputType.video),
      _Format('prores_4444xq', l10n.formatProRes4444Xq, 'mov',
          l10n.formatMovPicker, ExportOutputType.video),
      _Format('hap', l10n.formatHap, 'mov', l10n.formatMovPicker,
          ExportOutputType.video),
      _Format('hap_alpha', l10n.formatHapAlpha, 'mov', l10n.formatMovPicker,
          ExportOutputType.video),
      _Format('hap_q', l10n.formatHapQ, 'mov', l10n.formatMovPicker,
          ExportOutputType.video),
      _Format('qtrle', l10n.formatQtAnimation, 'mov', l10n.formatMovPicker,
          ExportOutputType.video),
      _Format('vp9', l10n.formatVp9, 'webm', l10n.formatWebmPicker,
          ExportOutputType.video),
      _Format('gif', l10n.formatGif, 'gif', l10n.formatGifPicker,
          ExportOutputType.video),
      _Format('webp', l10n.formatWebp, 'webp', l10n.formatWebpPicker,
          ExportOutputType.video),
      _Format('webp_lossless', l10n.formatWebpLossless, 'webp',
          l10n.formatWebpPicker, ExportOutputType.video),
      _Format('png', l10n.formatPngSequence, 'png', l10n.formatPngPicker,
          ExportOutputType.imageSequence),
      _Format('tiff', l10n.formatTiffSequence, 'tiff', l10n.formatTiffPicker,
          ExportOutputType.imageSequence),
      _Format('exr', l10n.formatExrSequence, 'exr', l10n.formatExrPicker,
          ExportOutputType.imageSequence),
      _Format('wav', l10n.formatWav, 'wav', l10n.formatWavPicker,
          ExportOutputType.audioOnly),
      _Format('m4a', l10n.formatM4a, 'm4a', l10n.formatM4aPicker,
          ExportOutputType.audioOnly),
    ];

List<_Format> get _loneFormats => [
      _Format('png_still', l10n.formatPngPicker, 'png', l10n.formatPngPicker,
          ExportOutputType.still),
      _Format('tiff_still', l10n.formatTiffPicker, 'tiff', l10n.formatTiffPicker,
          ExportOutputType.still),
      _Format('exr_still', l10n.formatExrPicker, 'exr', l10n.formatExrPicker,
          ExportOutputType.still),
      _Format('wav_stems', l10n.formatWav, 'wav', l10n.formatWavPicker,
          ExportOutputType.stems),
      _Format('m4a_stems', l10n.formatM4a, 'm4a', l10n.formatM4aPicker,
          ExportOutputType.stems),
      _Format('srt', l10n.exportCaptionsSrt, 'srt', l10n.exportCaptionsSrt,
          ExportOutputType.captions),
      _Format('vtt', l10n.exportCaptionsVtt, 'vtt', l10n.exportCaptionsVtt,
          ExportOutputType.captions),
    ];

_Format? _formatOf(String key) {
  final parts = key.split('.');
  final usual = [..._formats, ..._loneFormats]
      .where((f) => f.key == parts.first)
      .firstOrNull;
  if (usual == null || parts.length < 2) return usual;
  final ending = parts[1];
  return _Format(
      key,
      usual.label.replaceFirst('.${usual.extension}', '.$ending'),
      ending,
      usual.pickerLabel,
      usual.type);
}

String exportFormatLabel(String key) => _formatOf(key)?.label ?? key;

String exportEnding(String key) =>
    (_formatOf(key) ?? _formats.first).extension;

Set<String> get exportEndings =>
    {for (final f in [..._formats, ..._loneFormats]) f.extension, 'mkv'};

String exportFormatName(String key) => switch (key.split('.').first) {
      'h264' => 'H.264',
      'hevc' => 'HEVC',
      'vp9' => 'VP9',
      'av1' => 'AV1',
      'qtrle' => 'Animation',
      'png' => 'PNG',
      'tiff' => 'TIFF',
      'exr' => 'OpenEXR',
      'wav' => 'WAV',
      'm4a' => 'M4A',
      _ => exportFormatLabel(key)
          .replaceFirst(RegExp(r'\s*[(（][^)）]*[)）]$'), ''),
    };
