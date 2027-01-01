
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
    for (final f in _webFormats)
      if (_offered.contains(f.key)) f,
  ];
  return offered.isEmpty ? _desktopFormats.take(1).toList() : offered;
}

/// The keys the page can write, asked once rather than on each rebuild.
final Set<String> _offered = {
  for (final f in _webFormats)
    if (exportFormatCaps(codec: f.key).video) f.key,
};

_Format get _av1 => _Format('av1', l10n.formatAv1, 'webm',
    l10n.formatWebmPicker, ExportOutputType.video);

/// The browser build lists AV1 after VP9.
List<_Format> get _webFormats => [
      for (final f in _desktopFormats)
        if (f.key != 'av1') f,
      _av1,
    ];

/// H.264 first because it is the delivery default; the sequences and the
/// sound-only containers after it, because they are the specialist choices.
List<_Format> get _desktopFormats => [
      _Format('h264', l10n.formatH264, 'mp4', l10n.formatMp4Picker,
          ExportOutputType.video),
      _Format('hevc', l10n.formatHevc, 'mp4', l10n.formatMp4Picker,
          ExportOutputType.video),
      _av1,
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
      ..._extras,
    ];

const Map<String, (String, String, String)> _extraCodecs = {
  'cineform': ('CineForm', 'mov', 'gopro cfhd'),
  'dnxhr': ('DNxHR', 'mov', 'dnxhd avid lb sq hq hqx 444'),
  'ffv1': ('FFV1', 'mkv', 'lossless archive'),
  'flac': ('FLAC', 'flac', 'audio sound lossless'),
  'jpeg2000': ('JPEG 2000', 'mov', 'jp2 j2k dcp lossless'),
  'magicyuv': ('MagicYUV', 'mov', 'lossless'),
  'mjpeg': ('Motion JPEG', 'mov', 'mjpeg mjpg'),
  'mp3': ('MP3', 'mp3', 'audio sound'),
  'mpeg2': ('MPEG-2', 'mp4', 'mpeg2 dvd broadcast'),
  'utvideo': ('Ut Video', 'mov', 'utvideo lossless'),
};

const Map<String, String> _dnxhrKinds = {
  'dnxhr_lb': 'LB',
  'dnxhr_sq': 'SQ',
  'dnxhr_hq': 'HQ',
  'dnxhr_hqx': 'HQX',
  'dnxhr_444': '444',
};

const String _usualDnxhr = 'dnxhr_hqx';

Iterable<_Format> get _extras => [
      for (final MapEntry(key: codec, value: (name, ending, _))
          in _extraCodecs.entries)
        for (final key in codec == 'dnxhr' ? _dnxhrKinds.keys : [codec])
          _Format(
              key,
              '$name (.$ending)',
              ending,
              switch (ending) {
                'mov' => l10n.formatMovPicker,
                'mp4' => l10n.formatMp4Picker,
                _ => name,
              },
              codec == ending
                  ? ExportOutputType.audioOnly
                  : ExportOutputType.video),
    ];

String? exportExtraOf(String key) {
  final codec = exportCodecOf(key).split('_').first;
  return _extraCodecs.containsKey(codec) ? codec : null;
}

List<String> exportOffered(List<String> added, Iterable<String> used) {
  final here = used.map(exportCodecOf).toSet();
  final dnxhr = here.where(_dnxhrKinds.containsKey).firstOrNull;
  bool offers(String key) => switch (exportExtraOf(key)) {
        null => true,
        'dnxhr' => key == (dnxhr ?? _usualDnxhr) &&
            (dnxhr != null || added.contains('dnxhr')),
        final codec => here.contains(key) || added.contains(codec),
      };
  return [
    for (final f in _formats)
      if (offers(f.key)) f.key,
  ];
}

typedef ExportExtra = ({
  String codec,
  String name,
  String words,
  String containers,
  bool alpha,
});

List<ExportExtra> get exportExtras => [
      if (!kIsWeb)
        for (final MapEntry(key: codec, value: (name, _, words))
            in _extraCodecs.entries)
          if (codec == 'dnxhr' ? _usualDnxhr : codec case final key)
            (
              codec: codec,
              name: name,
              words: words,
              containers: exportContainers
                  .where(exportContainersOf(key).contains)
                  .map(exportContainerName)
                  .join(', '),
              alpha: exportCapsOf(key).alpha,
            ),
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
      for (final f in _extras)
        if (f.type == ExportOutputType.audioOnly)
          _Format('${f.key}_stems', f.label, f.extension, f.pickerLabel,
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

Set<String> exportEndings(List<String> added) => {
      for (final key in exportOffered(added, const [])) exportEnding(key),
      for (final f in _loneFormats)
        if (exportExtraOf(f.key) == null) f.extension,
      'mkv',
    };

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
