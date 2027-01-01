part of 'export_dialog_frb.dart';

enum _Tone { error, warning, note }

typedef _Check = ({
  _Tone tone,
  String id,
  String text,
  String? fix,
  VoidCallback? mend
});

const int _mostChecks = 2;
const double _checksHeight = 168;
const double _lowRate = 0.042;
const List<int> _smaller = [1080, 720, 540, 360];

extension _Checks on _ExportDialogState {
  Object get _target => (
        _path,
        _captionsOut,
        _stems && _on.isEmpty,
        [for (final a in _alsoSpec) '${a.codec}${a.suffix}'].join('/'),
      );

  BridgeExportFaults? get _found =>
      widget.file == null ? _faults : widget.file!.faults;

  BridgeExportFaults? get _inTheWay {
    final (file, list) = (widget.file, widget.list);
    final asked = file == null || list == null
        ? _faultsPath == _path
        : list.standing(file, list.rows) == null;
    return asked && _found?.there != null ? _found : null;
  }

  bool get _overwrites {
    final file = widget.file;
    final over = file == null
        ? _over == _target
        : widget.list!.groupOf(file).over;
    return over && !(_inTheWay?.own ?? false);
  }

  void _setOver(bool on) {
    if (widget.file case final file?) return widget.list!.overwrite(file, on);
    _edit(() => _over = on ? _target : null);
  }

  String? get _lands => widget.file != null
      ? widget.file!.lands.firstOrNull ?? _path
      : _overwrites
          ? _path
          : _inTheWay?.free ?? _path;

  bool _taken(String path) => exportPathTaken(
      path: path,
      codec: _format.key,
      captions: _captionsOut,
      also: _spec.also,
      except: widget.queued);

  String? get _free {
    final path = _lands;
    if (path == null || _overwrites || !_taken(path)) return path;
    return exportFreePath(
        path: path,
        codec: _format.key,
        captions: _captionsOut,
        also: _spec.also);
  }

  Future<void> _relinkFirst(BridgeExportFaults found) async {
    final app = context.read<LumitState>();
    if (await relinkFootage(app, found.missing.first) && mounted) {
      app.notifyDocumentChanged();
      _edit(() {});
    }
  }

  void _unmute(BridgeExportFaults found) {
    try {
      widget.comp.setSwitchOnLayers(
          clicked: found.muted.first,
          layers: found.muted,
          switch_: BridgeLayerSwitch.audible,
          on_: true);
    } catch (_) {
      return;
    }
    context.read<LumitState>().notifyDocumentChanged();
    _edit(() {});
  }

  void _cutTo(int start, int end) => _edit(() {
        _span = _Span.custom;
        _rangeStart = start;
        _rangeEnd = end;
        _showRange();
      });

  (int, int)? get _low {
    if (!_caps.bitRate || !_caps.video || _bitrateBps <= 0 || _rate <= 0) {
      return null;
    }
    final (width, height) = _outputSize;
    final short = min(width, height);
    double each(num scale) =>
        _bitrateBps / (width * height * scale * scale * _rate);
    if (each(1) >= _lowRate) return null;
    final to = _smaller.firstWhere(
        (side) => side < short && each(side / short) >= _lowRate,
        orElse: () => min(short, _smaller.last));
    int even(int side) => (side * to / short / 2).round() * 2;
    return to == short ? (width, height) : (even(width), even(height));
  }

  bool get _reshaped {
    if (!_resize || !_picture) return false;
    final (width, height) = _outputSize;
    final wide = _crop?.width ?? _compWidth;
    final high = _crop?.height ?? _compHeight;
    final scale = min(width / wide, height / high);
    return max(width - wide * scale, height - high * scale) >= 2;
  }

  List<_Check> get _checks {
    final found = _found;
    final (start, end) = _range;
    final name = _ExportDialogState._leaf(_lands ?? _stayingName);
    final live = widget.queued == null;
    final wants = widget.list?.bytes?.toDouble() ?? _fileBytes;
    final room = _remoteStays ? null : found?.room;
    final there = _remoteStays ? null : _inTheWay;
    final video = _format.type == ExportOutputType.video;
    final opaque = _picture && live && _seeThrough && !_alphaChannel;
    final keeps = _format.key.startsWith('hap') ? 'hap_alpha' : 'prores_4444';
    final carrier = _formatOf(
        exportFormatKey(keeps, exportContainerOf(_format.key)) ?? keeps);
    _Check line(_Tone tone, String id, String text,
            [String? fix, VoidCallback? mend]) =>
        (tone: tone, id: id, text: text, fix: fix, mend: mend);
    return [
      if (_refusal.isNotEmpty)
        line(_Tone.error, 'refused', _refusal,
            _addon != null ? l10n.openAddons : null, _openAddons),
      if (wants != null && room != null && wants > room)
        line(
            _Tone.error,
            'room',
            l10n.exportCheckRoom(fileSize(wants.round()), fileSize(room.toInt())),
            l10n.exportCheckFolder,
            widget.list == null ? _choose : _pickFolder),
      if (_limits && _bitrateBps <= 0)
        line(_Tone.error, 'fit',
            l10n.exportCheckFit('${_ExportDialogState._typed(_maxSize)} ${l10n.unitMb}')),
      if (live && found != null) ...[
        if (found.missing.isNotEmpty && _lacking.isEmpty)
          line(
              _Tone.warning,
              'missing',
              l10n.exportCheckMissing(found.missing.length, found.missingName),
              l10n.relinkEllipsis,
              () => _relinkFirst(found)),
        if (found.solo > 0)
          line(
              _Tone.warning,
              'solo',
              l10n.exportCheckSolo(found.solo),
              _picture ? l10n.exportCheckIgnoreSolo : null,
              () => _edit(() => _honourSolo = false)),
      ],
      if (_picture && _quality > 1)
        line(
            _Tone.warning,
            'quality',
            l10n.exportCheckQuality(_qualityLabel(_quality)),
            l10n.exportQualityFull,
            () => _edit(() => _quality = 1)),
      if (_picture && !_effects)
        line(_Tone.warning, 'effects', l10n.exportCheckEffects,
            l10n.exportCheckTurnOn, () => _edit(() => _effects = true)),
      if (video && end - start == 1 && _limit > 1)
        line(
            _Tone.warning,
            'frame',
            l10n.exportCheckOneFrame,
            l10n.exportSpanWholeComp,
            () => _edit(() {
                  _span = _automatic && _editFrames > 0
                      ? _Span.edit
                      : _Span.wholeComp;
                  _showRange();
                }))
      else if (live && found != null && _picture) ...[
        if (found.showsFrom > start && found.showsFrom < end)
          line(
              _Tone.warning,
              'before',
              l10n.exportCheckBefore(_clock(found.showsFrom)),
              l10n.exportCheckStart,
              () => _cutTo(found.showsFrom, end)),
        if (found.showsTo > start && found.showsTo < end)
          line(
              _Tone.warning,
              'after',
              l10n.exportCheckAfter(_clock(found.showsTo)),
              l10n.exportCheckEnd,
              () => _cutTo(start, found.showsTo)),
      ],
      if (live && found != null && found.muted.isNotEmpty)
        line(_Tone.warning, 'muted', l10n.exportCheckMuted,
            l10n.tipTransportUnmute, () => _unmute(found)),
      if (opaque && (_caps.alpha || carrier != null))
        line(
            _Tone.warning,
            'alpha',
            l10n.exportCheckAlpha(name),
            _caps.alpha
                ? l10n.exportCheckKeepAlpha
                : l10n.exportCheckUse(carrier!.label), () {
          if (!_caps.alpha) _setFormat(carrier!);
          _edit(() {
            _alphaChannel = true;
            _straightAlpha = _caps.straightAlpha;
          });
        }),
      if (there != null && _overwrites)
        line(
            _Tone.warning,
            'there',
            l10n.exportCheckOverwrites(there.there!),
            l10n.exportKeepBoth,
            () => _setOver(false)),
      if (there != null && !_overwrites)
        line(
            _Tone.note,
            'there',
            l10n.exportCheckThere(there.there!),
            there.own ? null : l10n.exportOverwrite,
            () => _setOver(true)),
      if (_low case (final width, final height)?)
        line(
            _Tone.warning,
            'low',
            l10n.exportCheckLow(
                l10n.exportReadingVideoRate(
                    _ExportDialogState._megabits(_bitrateBps / 1e6)),
                l10n.exportReadingSize('${_outputSize.$1}', '${_outputSize.$2}')),
            width == _outputSize.$1
                ? null
                : l10n.exportReadingSize('$width', '$height'),
            () => _edit(() {
                  _resize = true;
                  _resizeWidth = width;
                  _resizeHeight = height;
                  _aspect = width / height;
                })),
      if (_reshaped && !_fill && !_alphaChannel)
        line(_Tone.note, 'bars', l10n.exportCheckBars(name),
            l10n.exportShapeFill, () => _edit(() => _fill = true)),
    ];
  }

  Widget _checkLines(LumitTheme t) {
    final checks = _checks;
    if (checks.isEmpty) return const SizedBox.shrink();
    final folds = checks.length > _mostChecks;
    final shown = folds && !_allChecks ? checks.take(1) : checks;
    return Semantics(
      container: true,
      label: l10n.exportChecks,
      child: Container(
        key: const ValueKey('export-checks'),
        constraints: const BoxConstraints(maxHeight: _checksHeight),
        decoration:
            BoxDecoration(border: Border(top: BorderSide(color: t.hairline))),
        padding: const EdgeInsets.symmetric(
            horizontal: dialogPadding, vertical: 6),
        child: SingleChildScrollView(
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              for (final check in shown) _checkLine(t, check),
              if (folds)
                Align(
                  alignment: AlignmentDirectional.centerStart,
                  child: HouseButton(
                    key: const ValueKey('export-checks-more'),
                    small: true,
                    frameless: true,
                    onPressed: () => _edit(() => _allChecks = !_allChecks),
                    child: Text(_allChecks
                        ? l10n.exportCheckFewer
                        : l10n.exportCheckMore(checks.length - 1)),
                  ),
                ),
            ],
          ),
        ),
      ),
    );
  }

  Widget _checkLine(LumitTheme t, _Check check) => ConstrainedBox(
        key: ValueKey<String>('export-check-${check.id}'),
        constraints: const BoxConstraints(minHeight: exportRowHeight),
        child: Row(children: [
          SizedBox.square(
            dimension: 13,
            child: check.tone == _Tone.note
                ? Center(
                    child: Container(
                      width: 5,
                      height: 5,
                      decoration: BoxDecoration(
                          shape: BoxShape.circle, color: t.textMuted),
                    ),
                  )
                : glyph.LumitIcon(LumitIcons.missing,
                    size: 13,
                    colour:
                        check.tone == _Tone.error ? t.error : t.warning),
          ),
          const SizedBox(width: 8),
          Expanded(
            child: Text(check.text,
                style: t.small,
                maxLines: 2,
                overflow: TextOverflow.ellipsis),
          ),
          if (check.fix case final fix?) ...[
            const SizedBox(width: 8),
            HouseButton(
              key: ValueKey<String>('export-check-fix-${check.id}'),
              small: true,
              onPressed: check.mend,
              child: Text(fix),
            ),
          ],
        ]),
      );
}
