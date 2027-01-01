
part of 'export_dialog_frb.dart';

class _Also {
  String codec;
  final TextEditingController suffix;
  final BridgeExportSpec? spec;
  _Also(this.codec, String suffix, [this.spec])
      : suffix = TextEditingController(text: suffix);
}

/// The most files the engine writes beside the chosen one.
const int _mostAlso = 3;

extension _AlsoRows on _ExportDialogState {
  /// The extra files as the spec carries them. An export sent to another
  /// computer leaves them out on the way.
  List<BridgeExportAlso> get _alsoSpec => [
        for (final a in _also)
          BridgeExportAlso(
              codec: a.codec, suffix: a.suffix.text.trim(), spec: a.spec),
      ];

  /// The formats the engine would write beside the chosen one as it stands,
  /// asked as each field changes rather than on a rebuild.
  void _recomputeAlso() {
    String checkWith(List<BridgeExportAlso> also) {
      _alsoProbe = also;
      try {
        return widget.comp.exportSpecCheck(spec: _spec);
      } finally {
        _alsoProbe = null;
      }
    }

    _alsoOffered = _on.isNotEmpty || checkWith(const []).isNotEmpty
        ? const []
        : [
            for (final codec in exportOffered(
                _added, [_format.key, for (final a in _also) a.codec]))
              if (checkWith([BridgeExportAlso(codec: codec, suffix: '_')])
                  .isEmpty)
                codec,
          ];
  }

  String _freeSuffix(String codec) {
    final ext = _extensionOf(codec);
    final taken = {
      if (_format.extension == ext) '',
      for (final a in _also)
        if (_extensionOf(a.codec) == ext) a.suffix.text.trim(),
    };
    var n = 1;
    var suffix = '';
    while (taken.contains(suffix)) {
      suffix = '_${++n}';
    }
    return suffix;
  }

  String _extensionOf(String codec) =>
      _formatOf(codec)?.extension ?? codec;

  List<Widget> _alsoRows(LumitTheme t) {
    final remote = _on.isNotEmpty;
    final reason = remote ? l10n.tipExportAlsoRemote : null;
    return [
      for (final (i, a) in _also.indexed)
        _row(
          t,
          i == 0 ? l10n.exportAlsoWrite : '',
          _why(
            reason,
            Row(children: [
              Expanded(
                child: dialogDropdown<String>(
                  t,
                  id: 'export-also-format-$i',
                  value: a.codec,
                  options: {a.codec, ..._alsoOffered}.toList(),
                  label: exportFormatLabel,
                  onChanged: remote
                      ? null
                      : (codec) => _edit(() => a.codec = codec),
                ),
              ),
              const SizedBox(width: 6),
              HouseTextField(
                key: ValueKey('export-also-suffix-$i'),
                controller: a.suffix,
                width: exportAlsoSuffixWidth,
                hint: l10n.exportAlsoSuffix,
                fill: t.surface0,
                submitOnLostFocus: true,
                onSubmitted: (_) => _edit(() {}),
              ),
              const SizedBox(width: 6),
              _stripButton(t, 'export-also-remove-$i', l10n.exportAlsoRemove,
                  () => _edit(() => _also.removeAt(i).suffix.dispose())),
            ]),
          ),
          dimmed: remote,
        ),
      if (!remote && _also.length < _mostAlso && _alsoOffered.isNotEmpty)
        _row(
          t,
          _also.isEmpty ? l10n.exportAlsoWrite : '',
          Align(
            alignment: AlignmentDirectional.centerStart,
            child: _stripButton(
              t,
              'export-also-add',
              l10n.exportAlsoAdd,
              () => _edit(() {
                final written = {
                  _format.extension,
                  for (final a in _also) _extensionOf(a.codec),
                };
                final codec = _alsoOffered.firstWhere(
                    (c) => !written.contains(_extensionOf(c)),
                    orElse: () => _alsoOffered.first);
                _also.add(_Also(codec, _freeSuffix(codec)));
              }),
            ),
          ),
        ),
    ];
  }
}

const double exportAlsoSuffixWidth = 96;
