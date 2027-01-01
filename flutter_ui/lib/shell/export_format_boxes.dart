part of 'export_dialog_frb.dart';

const double exportContainerWidth = 112;

const List<String> _videoContainers = ['mp4', 'mov', 'mkv', 'webm'];

const String _animated = 'animated';
const String _sequence = 'sequence';
const String _soundOnly = 'sound';

const Map<String, String> _landsOn = {
  'mp4': 'h264',
  'mov': 'prores_hq',
  'mkv': 'h264',
  'webm': 'vp9',
  _animated: 'gif',
  _sequence: 'png',
  _soundOnly: 'wav',
};

const Map<String, String> _usualSound = {
  'mp4': 'aac',
  'mov': 'pcm',
  'mkv': 'pcm',
  'webm': 'opus',
};

const List<String> _soundNames = ['aac', 'pcm', 'opus'];

const Map<String, String> _alsoCalled = {
  'h264': 'h264 avc x264 264',
  'hevc': 'h.265 h265 x265 265',
  'av1': 'av01 svt aom',
  'hap': 'vj media server led',
  'hap_alpha': 'vj media server led',
  'hap_q': 'vj media server led',
  'qtrle': 'quicktime qtrle',
  'vp9': 'webm',
  'png': 'images stills',
  'tiff': 'images stills tif',
  'exr': 'exr images stills',
  'wav': 'audio pcm uncompressed',
  'm4a': 'audio aac',
};

final Map<String, BridgeFormatCaps> _capsRead = {};

BridgeFormatCaps exportCapsOf(String key) =>
    _capsRead[key] ??= exportFormatCaps(codec: key);

const Map<String, double> _pixelBytes = {
  'prores_proxy': 0.09,
  'prores_lt': 0.2,
  'prores_422': 0.3,
  'prores_hq': 0.44,
  'prores_4444': 0.66,
  'prores_4444xq': 1,
  'hap': 0.5,
  'hap_alpha': 1,
  'hap_q': 1,
  'qtrle': 1.9,
  'gif': 0.6,
  'webp': 0.11,
  'webp_lossless': 0.8,
  'png': 1.7,
  'tiff': 3,
  'exr': 4.4,
  'dnxhr_lb': 0.09,
  'dnxhr_sq': 0.29,
  'dnxhr_hq': 0.44,
  'dnxhr_hqx': 0.44,
  'dnxhr_444': 0.88,
  'cineform': 1.2,
  'ffv1': 1,
  'utvideo': 1.3,
  'magicyuv': 1.3,
  'jpeg2000': 1.2,
  'mjpeg': 0.15,
};

double? exportPixelBytes(String codec, int depth) {
  final bytes = _pixelBytes[codec];
  if (bytes == null) return null;
  return switch (codec) {
    'png' || 'tiff' when depth >= 16 => bytes * 2,
    'exr' when depth >= 32 => bytes * 2,
    'ffv1' || 'jpeg2000' when depth > 8 => bytes * 3,
    _ => bytes,
  };
}

String exportCodecOf(String key) => key.split('.').first;

String exportContainerOf(String key) {
  if (key.split('.') case [_, final container, _]) return container;
  final format = _formatOf(key) ?? _formats.first;
  return switch (format.type) {
    ExportOutputType.imageSequence || ExportOutputType.still => _sequence,
    ExportOutputType.audioOnly ||
    ExportOutputType.stems ||
    ExportOutputType.captions =>
      _soundOnly,
    ExportOutputType.video => _videoContainers.contains(format.extension)
        ? format.extension
        : _animated,
  };
}

String? exportSoundOf(String key) {
  if (key.split('.') case [_, _, final sound]) return sound;
  return _usualSound[exportContainerOf(key)];
}

String? exportFormatKey(String codec, String container, [String? sound]) {
  if (_formatOf(codec) == null) return null;
  final home = exportContainerOf(codec);
  final usual = _usualSound[home];
  if (usual == null) return container == home ? codec : null;
  final here = _usualSound[container];
  for (final s in [
    if (sound != null) sound,
    usual,
    if (here != null) here,
  ]) {
    if (container == home && s == usual) return codec;
    final key = '$codec.$container.$s';
    if (exportCapsOf(key).video) return key;
  }
  return null;
}

final Map<String, List<String>> _homes = {
  for (final f in _formats) f.key: _homesOf(f.key),
};

List<String> _homesOf(String codec) {
  final home = exportContainerOf(codec);
  final video = [
    for (final c in _videoContainers)
      if (exportFormatKey(codec, c) != null) c,
  ];
  return video.contains('mp4') ? video : [home, ...video.where((c) => c != home)];
}

List<String> exportContainersOf(String codec) => _homes[codec] ?? const [];

final List<String> exportContainers = [
  for (final c in _landsOn.keys)
    if (_homes.values.any((homes) => homes.contains(c))) c,
];

List<String> exportSoundsOf(String key) => [
      for (final s in _soundNames)
        if (exportFormatKey(exportCodecOf(key), exportContainerOf(key), s)
            case final k? when exportSoundOf(k) == s)
          s,
    ];

String? _ownSound(String key) =>
    key == exportFormatKey(exportCodecOf(key), exportContainerOf(key))
        ? null
        : exportSoundOf(key);

String exportInContainer(String key, String container, {bool clear = false}) {
  final sound = _ownSound(key);
  final lands =
      clear && container == 'mov' ? 'prores_4444' : _landsOn[container]!;
  return exportFormatKey(exportCodecOf(key), container, sound) ??
      exportFormatKey(lands, container, sound) ??
      _formats
          .map((f) => exportFormatKey(f.key, container, sound))
          .nonNulls
          .first;
}

String exportContainerName(String container) => switch (container) {
      'webm' => 'WebM',
      _animated => l10n.exportTypeAnimatedImage,
      _sequence => l10n.exportTypeImageSequence,
      _soundOnly => l10n.exportTypeAudioOnly,
      _ => container.toUpperCase(),
    };

String _soundName(String sound) => sound == 'opus' ? 'Opus' : sound.toUpperCase();

String? _sizeWords(double? bytes) {
  if (bytes == null || bytes <= 0) return null;
  final large = bytes >= 1e9;
  final n = max(bytes / (large ? 1e9 : 1e6), 0.1);
  return '${n < 9.95 ? n.toStringAsFixed(1) : n.round()} '
      '${large ? l10n.unitGb : l10n.unitMb}';
}

typedef _Boxed = ({String container, String? codec});

class ExportFormatBoxes extends StatelessWidget {
  final List<String> keys;
  final ValueChanged<List<String>> onChanged;
  final double? Function(String codec) bytes;
  final bool clear;

  final List<String> added;

  final void Function(List<String> terms)? onAdd;

  const ExportFormatBoxes({
    super.key,
    required this.keys,
    required this.onChanged,
    required this.bytes,
    this.clear = false,
    this.added = const [],
    this.onAdd,
  });

  String _named(Iterable<String> containers) =>
      containers.map(exportContainerName).join(', ');

  String _finds(String codec, Iterable<String> containers) =>
      '${exportFormatName(codec)} '
      '${_alsoCalled[codec] ?? _extraCodecs[exportExtraOf(codec)]?.$3 ?? ''} '
      '${_named(containers)}';

  Widget? _mark(String codec) => exportCapsOf(codec).alpha
      ? const glyph.LumitIcon(LumitIcons.transparency, size: 12)
      : null;

  String _spoken(String codec, String? needs, String? size) => [
        exportFormatName(codec),
        if (needs != null) needs,
        if (exportCapsOf(codec).alpha) l10n.exportCodecKeepsTransparency,
        if (size != null) size,
      ].join(', ');

  static T? _best<T>(List<T> hits, String? Function(T) codec) {
    final first = hits.firstOrNull;
    if (first == null || !(codec(first)?.startsWith('prores') ?? false)) {
      return first;
    }
    return hits.firstWhere((h) => codec(h) == 'prores_hq', orElse: () => first);
  }

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    final containers = keys.map(exportContainerOf).toSet();
    final codecs = keys.map(exportCodecOf).toSet();
    bool fits(String codec) =>
        containers.every(exportContainersOf(codec).contains);
    final sizes = <String, String?>{};
    String? size(String codec) =>
        sizes[codec] ??= _sizeWords(bytes(codec));

    final all = exportOffered(added, keys);
    final offered = exportContainers;
    final here = containers.length == 1 ? containers.single : '';
    final inOrder = [...all.where(fits), ...all.where((c) => !fits(c))];

    (List<_Boxed>, (_Boxed,)?) findPair(List<String> terms) {
      final named = [
        for (final c in offered)
          if (terms.isEmpty || menuFinds(exportContainerName(c), terms))
            (container: c, codec: null),
      ];
      if (terms.isEmpty) return (named, null);
      final asked = offered
          .where((c) => terms.contains(exportContainerName(c).toLowerCase()))
          .firstOrNull;
      final shown = <_Boxed>[
        ...named,
        for (final c in all)
          if (menuFinds(_finds(c, exportContainersOf(c)), terms))
            (
              container: exportContainersOf(c).contains(asked)
                  ? asked!
                  : exportContainersOf(c).contains(here)
                      ? here
                      : exportContainersOf(c).first,
              codec: c,
            ),
      ];
      final best = _best(shown, (b) => b.codec);
      return (shown, best == null ? null : (best,));
    }

    (List<String>, (String,)?) findCodec(List<String> terms) {
      final shown = [
        for (final c in inOrder)
          if (terms.isEmpty ||
              menuFinds(
                  _finds(c, fits(c) ? containers : exportContainersOf(c)),
                  terms))
            c,
      ];
      final best = terms.isEmpty
          ? null
          : _best(shown.where(fits).toList(), (c) => c);
      return (shown, best == null ? null : (best,));
    }

    return Row(children: [
      dialogDropdown<_Boxed>(
        t,
        id: 'export-container',
        width: exportContainerWidth,
        value: (container: here, codec: null),
        options: [
          for (final c in offered) (container: c, codec: null),
          for (final c in all)
            for (final home in exportContainersOf(c))
              (container: home, codec: c),
        ],
        label: (b) => switch (b.codec) {
          final codec? => exportFormatName(codec),
          null when b.container.isEmpty => l10n.exportMixed,
          null => exportContainerName(b.container),
        },
        find: findPair,
        aside: (b) => b.codec == null ? null : exportContainerName(b.container),
        mark: (b) => b.codec == null ? null : _mark(b.codec!),
        figure: (b) => b.codec == null ? null : size(b.codec!),
        section: (b) => b.codec == null
            ? _videoContainers.contains(b.container)
            : null,
        spoken: (b) => switch (b.codec) {
          final codec? => _spoken(
              codec, exportContainerName(b.container), size(codec)),
          null => exportContainerName(b.container),
        },
        onChanged: (b) => onChanged([
          for (final key in keys)
            b.codec == null
                ? exportInContainer(key, b.container, clear: clear)
                : exportFormatKey(b.codec!, b.container, _ownSound(key))!,
        ]),
      ),
      const SizedBox(width: 6),
      Expanded(
        child: dialogDropdown<String>(
          t,
          id: 'export-codec',
          value: codecs.length == 1 ? codecs.single : '',
          options: inOrder,
          label: (c) => c.isEmpty ? l10n.exportMixed : exportFormatName(c),
          find: findCodec,
          takes: fits,
          section: fits,
          aside: (c) => fits(c) ? null : _named(exportContainersOf(c)),
          mark: _mark,
          figure: size,
          spoken: (c) => _spoken(
              c,
              fits(c)
                  ? null
                  : l10n.exportCodecNeeds(exportContainersOf(c)
                      .map(exportContainerName)
                      .reduce(l10n.exportCodecEither)),
              size(c)),
          foot: onAdd == null ? null : (l10n.exportCodecsAdd, onAdd!),
          onChanged: (codec) => onChanged([
            for (final key in keys)
              exportFormatKey(codec, exportContainerOf(key), _ownSound(key))!,
          ]),
        ),
      ),
    ]);
  }
}
