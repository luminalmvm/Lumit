part of 'particle_designer.dart';

Future<ui.Image> _decodeRgba(Uint8List bytes, int w, int h) {
  final done = Completer<ui.Image>();
  ui.decodeImageFromPixels(bytes, w, h, ui.PixelFormat.rgba8888, done.complete);
  return done.future;
}

typedef _Look = ({double ink, double white});

typedef _Judge = ({BridgeRenderedFrame? under, _Look? look, int frame});

_Look _lookOf(BridgeRenderedFrame f, BridgeRenderedFrame? under) {
  final a = f.rgba;
  final b = under != null && under.rgba.length == a.length ? under.rgba : null;
  var ink = 0, white = 0;
  for (var i = 0; i + 3 < a.length; i += 4) {
    var d = 0;
    for (var c = i; c < i + 3; c++) {
      d = math.max(d, (a[c] - (b?[c] ?? 0)).abs());
    }
    ink += d;
    if (d > 24 && math.min(a[i], math.min(a[i + 1], a[i + 2])) > 235) white++;
  }
  final n = math.max(1, a.length ~/ 4);
  return (ink: ink / (255 * n), white: white / n);
}

bool _sound(_Look v, _Look ref) =>
    (ref.ink < 0.002 || v.ink >= 0.25 * ref.ink) &&
    v.white <= math.max(0.08, 3 * ref.white);

extension _Preview on _ParticleDesignerState {
  void _readComp() {
    try {
      final s = widget.comp.getSettings();
      _comp = Size(s.width.toDouble(), s.height.toDouble());
      if (s.fpsNum > 0 && s.fpsDen > 0) _fps = s.fpsNum / s.fpsDen;
    } catch (_) {}
    _length = math.max(1, (_fps * _loop.inMilliseconds / 1000).round());
  }

  void _readWires() {
    if (_playing || _dragging || !mounted) return;
    if (_boxAt != _frame) {
      _boxAt = _frame;
      try {
        final ui = Provider.of<LumitUiState>(context, listen: false);
        final (:boxes, :entries) = compLayerBoxes(ui, widget.comp, _frame);
        final id = widget.layer.internallayerId;
        _box = boxes.where((b) => b.id == id).firstOrNull;
        _layerLabel = entries[id]?.info.label ?? 0;
      } catch (_) {
        _box = null;
      }
    }
    try {
      _wires = _box == null
          ? null
          : widget.layer.getParticleWires(
              effect: _system, atFrame: _frame, staged: _stack());
    } catch (_) {
      _wires = null;
    }
  }

  void _wireMoved(Map<String, BridgeEffectValue> values, {required bool done}) {
    if (_dropped) return;
    _closeTiles();
    final before = _wireBefore ??= _now();
    _coalesce = null;
    _redraw(() {
      _dragging = !done;
      for (final e in values.entries) {
        for (final id in particulateShared.contains(e.key)
            ? _values.keys
            : [_system]) {
          _values[id]?[e.key] = e.value;
        }
      }
      if (done) {
        _push(before);
        _wireBefore = null;
        _readWires();
      }
    });
    _changed();
  }

  void _cancelWire() {
    final before = _wireBefore;
    if (before == null) return;
    _redraw(() {
      _values = before.values;
      _dragging = false;
      _wireBefore = null;
      _readWires();
    });
    _changed();
  }

  ParticleWiresHost? _wireHost(double scale) {
    final box = _box, wires = _wires, info = _info;
    final values = _values[_system];
    if (box == null || wires == null || info == null || values == null) {
      return null;
    }
    return ParticleWiresHost(
      box: box,
      fx: info,
      values: values,
      wires: wires,
      label: _layerLabel,
      frame: _frame,
      scale: scale,
      staged: () {
        final at = _copy(_values);
        return () => _stack(at);
      },
      write: _wireMoved,
      cancel: _cancelWire,
    );
  }

  void _requestPreview() {
    _dirty = true;
    if (_busy && (_playing || _dragging)) return;
    unawaited(_pump());
  }

  Future<ui.Image?> _draw(_Values? values,
      {required int edge, required bool tile, int? asked}) async {
    final got = await widget.comp.stillWithEffects(
      frame: _frame,
      maxEdge: edge,
      layer: widget.layer,
      staged: _stack(values),
      solo: _solo,
      dragging: _dragging && !tile,
      tile: tile,
    );
    final still = got.still;
    if (asked != null && asked == _asked) {
      _took(got);
      if (still != null) _still = still;
    }
    if (still == null) return null;
    return _decodeRgba(still.rgba, still.width, still.height);
  }

  void _took(BridgeParticlePreview got) {
    _amount = got.amount;
    final over = got.over;
    if (over == null) {
      _overShown = false;
      return;
    }
    if (_overShown || !mounted) return;
    _overShown = true;
    unawaited(showFrameOverBudget(
        context, Provider.of<LumitState>(context, listen: false), over));
  }

  Future<void> _pump() async {
    if (!_dirty || _edge <= 0 || !mounted) return;
    _dirty = false;
    _busy = true;
    final mine = ++_asked;
    bool latest() => mounted && mine == _asked;
    try {
      final image = await _draw(null, edge: _edge, tile: false, asked: mine);
      if (!latest()) {
        image?.dispose();
        return;
      }
      _redraw(() {
        _readWires();
        if (image != null) {
          _image?.dispose();
          _image = image;
        }
      });
      final other = _other;
      if (other != null && !_playing && !_dirty && _otherAt != _frame) {
        final b = await _draw(other, edge: _edge, tile: false);
        if (latest() && !_dirty && identical(other, _other)) {
          _redraw(() {
            _otherImage?.dispose();
            _otherImage = b;
            _otherAt = _frame;
          });
        } else {
          b?.dispose();
        }
      }
    } catch (_) {
    } finally {
      if (latest()) {
        _busy = false;
        if (_dirty) unawaited(_pump());
      }
    }
  }

  void _tick(Duration elapsed) {
    final step = (elapsed.inMicroseconds * _fps / 1e6).floor();
    final frame = _start + (_playFrom + step) % _length;
    if (frame == _frame) return;
    _redraw(() => _rowFrame.value = _frame = frame);
    _requestPreview();
  }

  void _setPlaying(bool on) {
    if (on == _playing) return;
    _redraw(() => _playing = on);
    if (on) {
      _playFrom = _frame - _start;
      _ticker.start();
    } else {
      _ticker.stop();
      _requestPreview();
    }
  }

  void _seek(int frame) {
    final at = _start + (frame - _start).clamp(0, _length - 1);
    if (at == _frame) return;
    _redraw(() => _rowFrame.value = _frame = at);
    _requestPreview();
  }

  void _setSolo(bool on) {
    _redraw(() {
      _solo = on;
      _otherAt = -1;
    });
    _requestPreview();
  }

  int get _most => _values.values.fold(
      0,
      (sum, v) =>
          sum +
          switch (v['physical_max_particles']) {
            BridgeEffectValue_Float(
              field0: BridgeScalar_Static(:final field0)
            ) =>
              field0.round(),
            _ => 0,
          });

  List<Map<String, BridgeEffectValue>> _vary(int count, {required bool wide}) {
    BridgeEffectInstance? of;
    for (final h in _stack()) {
      if (h.id() == _system) of = h;
    }
    if (of == null) return const [];
    final info = of.getInfo();
    final off = {...info.disabledRows, ...info.hiddenRows};
    final rows = <String>[];
    final locked = <String>[];
    for (final tab in _Tab.values) {
      (_locked.contains(tab) ? locked : rows)
          .addAll(_tabRows(tab).where((r) => !off.contains(r)));
    }
    try {
      return [
        for (final v in widget.layer.particleVariants(
            of: of,
            rows: rows,
            locked: locked,
            seed: _seed++,
            count: count,
            wide: wide))
          {for (final p in v.getInfo().values) p.id: p.value},
      ];
    } catch (_) {
      return const [];
    }
  }

  void _mutate({required bool wide}) {
    _closeTiles();
    final run = _tileRun;
    if (wide) {
      unawaited(_randomise(run));
      return;
    }
    final made = _vary(9, wide: false);
    if (made.isEmpty) return;
    _redraw(() {
      _variants = [];
      _tiles = [];
    });
    unawaited(_drawTiles(run, made));
  }

  Future<BridgeRenderedFrame?> _tileStill(_Values values, int frame,
      {bool off = false}) async {
    final stack = _stack(values);
    for (final h in stack) {
      if (off && _doc.containsKey(h.id())) h.setEnabled(enabled: false);
    }
    final got = await widget.comp.stillWithEffects(
      frame: frame,
      maxEdge: math.min(192, math.max(96, (_edge / 3).round())),
      layer: widget.layer,
      staged: stack,
      solo: _solo,
      dragging: false,
      tile: true,
    );
    return got.still;
  }

  Future<_Judge> _judge() async {
    _Judge? seen;
    for (final later in [0, 0.5, 1.0]) {
      final frame =
          _start + (_frame - _start + (later * _fps).round()) % _length;
      final under = await _tileStill(_values, frame, off: true);
      final ref = await _tileStill(_values, frame);
      final look = ref == null ? null : _lookOf(ref, under);
      seen ??= (under: under, look: look, frame: frame);
      if (look != null && look.ink >= 0.002) {
        return (under: under, look: look, frame: frame);
      }
    }
    return seen!;
  }

  Future<(BridgeRenderedFrame?, Map<String, BridgeEffectValue>)?> _soundTile(
      Map<String, BridgeEffectValue>? first,
      bool wide,
      _Judge judge,
      int run) async {
    var v = first;
    for (var tries = 0; tries < 4; tries++) {
      if (run != _tileRun || !mounted) return null;
      v ??= _vary(1, wide: wide).firstOrNull;
      if (v == null) return null;
      final still = await _tileStill({..._values, _system: v}, judge.frame);
      final look = judge.look;
      if (look == null ||
          still != null && _sound(_lookOf(still, judge.under), look)) {
        return (still, v);
      }
      v = null;
    }
    return null;
  }

  Future<void> _randomise(int run) async {
    try {
      final got = await _soundTile(null, true, await _judge(), run);
      if (got != null && run == _tileRun && mounted) _take(got.$2);
    } catch (_) {}
  }

  Future<void> _drawTiles(
      int run, List<Map<String, BridgeEffectValue>> made) async {
    try {
      final judge = await _judge();
      for (final first in made) {
        final got = await _soundTile(first, false, judge, run);
        final still = got?.$1;
        if (got == null || still == null) continue;
        final v = got.$2;
        final image = await _decodeRgba(still.rgba, still.width, still.height);
        final variants = _variants, tiles = _tiles;
        if (run != _tileRun || !mounted || variants == null || tiles == null) {
          image.dispose();
          return;
        }
        _redraw(() {
          variants.add(v);
          tiles.add(image);
        });
      }
    } catch (_) {}
  }

  void _closeTiles() {
    _tileRun++;
    final tiles = _tiles;
    if (tiles == null) return;
    _redraw(() {
      for (final tile in tiles) {
        tile?.dispose();
      }
      _tiles = null;
      _variants = null;
    });
  }

  void _take(Map<String, BridgeEffectValue> values) {
    _closeTiles();
    _edit(() => _values[_system] = Map.of(values));
  }

  Widget _middle(LumitTheme t) => Padding(
        padding: const EdgeInsets.fromLTRB(10, 8, 10, 8),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            _toolbar(t),
            const SizedBox(height: 8),
            Expanded(child: _previewBox(t)),
            const SizedBox(height: 4),
            _lifeStrip(t),
          ],
        ),
      );

  Widget _label(LumitTheme t, String text, bool on) => Text(text,
      style: t.small.copyWith(color: on ? t.textPrimary : t.textSecondary));

  Widget _toolbar(LumitTheme t) => SizedBox(
        height: Segment.height,
        child: Row(
          children: [
            Segment(children: [
              SegmentOption(
                key: const ValueKey('particle-designer-solo'),
                active: _solo,
                onTap: () => _setSolo(!_solo),
                child: _label(t, l10n.particleSolo, _solo),
              ),
            ]),
            const Spacer(),
            Segment(children: [
              SegmentOption(
                key: const ValueKey('particle-designer-compare'),
                active: _other != null,
                onTap: () => _setCompare(_other == null),
                child: _label(t, l10n.particleCompare, _other != null),
              ),
              if (_other != null) ...[
                SegmentOption(
                  key: const ValueKey('particle-designer-a'),
                  active: !_onB,
                  onTap: () => _flip(false),
                  child: _label(t, l10n.particleSideA, !_onB),
                ),
                SegmentOption(
                  key: const ValueKey('particle-designer-b'),
                  active: _onB,
                  onTap: () => _flip(true),
                  child: _label(t, l10n.particleSideB, _onB),
                ),
              ],
            ]),
            const SizedBox(width: 8),
            Segment(children: [
              SegmentOption(
                key: const ValueKey('particle-designer-mutate'),
                active: _tiles != null,
                onTap: () => _mutate(wide: false),
                child: _label(t, l10n.particleMutate, _tiles != null),
              ),
              SegmentOption(
                key: const ValueKey('particle-designer-randomise'),
                active: false,
                onTap: () => _mutate(wide: true),
                child: _label(t, l10n.particleRandomise, false),
              ),
            ]),
          ],
        ),
      );

  Widget _previewBox(LumitTheme t) => LayoutBuilder(builder: (context, c) {
        final aspect = _comp.width / math.max(1, _comp.height);
        final w = math.min(c.maxWidth, (c.maxHeight - 64) * aspect);
        final h = w / aspect;
        final ratio = MediaQuery.maybeDevicePixelRatioOf(context) ?? 1;
        final edge = (math.max(w, h) * ratio).clamp(64.0, 1600.0).round();
        if (edge != _edge) {
          _edge = edge;
          _otherAt = -1;
          scheduleMicrotask(_requestPreview);
        }
        final tiles = _tiles;
        final split = _other != null && !_playing && _otherImage != null;
        return Column(
          mainAxisAlignment: MainAxisAlignment.center,
          children: [
            SizedBox(
              width: w,
              height: h,
              child: ClipRRect(
                borderRadius: BorderRadius.circular(t.tokens.rSm),
                child: Stack(
                  fit: StackFit.expand,
                  children: [
                    GestureDetector(
                      supportedDevices: dragDevices,
                      key: const ValueKey('particle-designer-preview'),
                      behavior: HitTestBehavior.opaque,
                      onHorizontalDragUpdate: split
                          ? (d) => _redraw(() =>
                              _split = (d.localPosition.dx / w).clamp(0.0, 1.0))
                          : null,
                      child: CustomPaint(
                        painter: _PreviewPaint(
                          ground: t.surface0,
                          ink: t.textPrimary,
                          image: _image,
                          a: split ? (_onB ? _otherImage : _image) : null,
                          b: split ? (_onB ? _image : _otherImage) : null,
                          split: _split,
                        ),
                      ),
                    ),
                    if (_amount < 0.995)
                      PositionedDirectional(
                        start: 8,
                        top: 6,
                        child: GlassChip(
                          child: Text(
                            l10n.particleCapped((_amount * 100).round()),
                            key: const ValueKey('particle-designer-capped'),
                            style: t.small.copyWith(color: t.textSecondary),
                          ),
                        ),
                      ),
                    if (tiles == null && !split && !_playing)
                      if (_wireHost(w / math.max(1, _comp.width))
                          case final host?)
                        ViewerParticleWires.designer(
                          comp: widget.comp,
                          uiState:
                              Provider.of<LumitUiState>(context, listen: false),
                          host: host,
                        ),
                    if (tiles != null) _grid(t, tiles),
                  ],
                ),
              ),
            ),
            const SizedBox(height: 6),
            SizedBox(width: w, child: _transport(t)),
            SizedBox(
              width: w,
              child: ParticleCountLine(
                key: ValueKey<String>('particle-designer-count-$_head'),
                effectId: _head,
                frame: _frame,
                most: _most,
              ),
            ),
          ],
        );
      });

  Widget _grid(LumitTheme t, List<ui.Image?> tiles) => ColoredBox(
        color: t.surface0,
        child: Padding(
          padding: const EdgeInsets.all(2),
          child: Column(
            children: [
              for (var row = 0; row < 3; row++)
                Expanded(
                  child: Row(
                    children: [
                      for (var col = 0; col < 3; col++)
                        if (row * 3 + col case final i when i < tiles.length)
                          Expanded(
                            child: Padding(
                              padding: const EdgeInsets.all(2),
                              child: HoverMark(
                                builder: (context, lit) => GestureDetector(
                                  key: ValueKey<String>(
                                      'particle-designer-tile-$i'),
                                  behavior: HitTestBehavior.opaque,
                                  onTap: () {
                                    final v = _variants;
                                    if (v != null && i < v.length) _take(v[i]);
                                  },
                                  child: Container(
                                    decoration: BoxDecoration(
                                      color: t.surface1,
                                      borderRadius:
                                          BorderRadius.circular(t.tokens.rSm),
                                      border: Border.all(
                                          color: Color.lerp(
                                              t.hairline, t.accent, lit)!),
                                    ),
                                    clipBehavior: Clip.antiAlias,
                                    child: RawImage(
                                        image: tiles[i], fit: BoxFit.cover),
                                  ),
                                ),
                              ),
                            ),
                          )
                        else
                          const Spacer(),
                    ],
                  ),
                ),
            ],
          ),
        ),
      );

  Widget _transport(LumitTheme t) => SizedBox(
        height: 24,
        child: Row(
          children: [
            LumitTooltip(
              message:
                  _playing ? l10n.tipTransportPause : l10n.tipTransportPlay,
              child: HouseButton(
                key: const ValueKey('particle-designer-play'),
                small: true,
                frameless: true,
                padding: const EdgeInsets.all(3),
                onPressed: () => _setPlaying(!_playing),
                child: glyph.LumitIcon(
                    _playing ? LumitIcons.pause : LumitIcons.play,
                    size: 12,
                    colour: t.textSecondary),
              ),
            ),
            const SizedBox(width: 6),
            Expanded(
              child: LayoutBuilder(
                builder: (context, c) => HouseSlider(
                  key: const ValueKey('particle-designer-scrub'),
                  value: (_frame - _start).toDouble(),
                  min: 0,
                  max: math.max(1, _length - 1).toDouble(),
                  step: 1,
                  width: c.maxWidth,
                  showValue: false,
                  onChangeStart: () => _setPlaying(false),
                  onChanged: (v) => _seek(_start + v.round()),
                ),
              ),
            ),
            const SizedBox(width: 8),
            Text(
              '${_frame - _start + 1}/$_length',
              style: t.small.copyWith(
                color: t.textMuted,
                fontFeatures: const [FontFeature.tabularFigures()],
              ),
            ),
          ],
        ),
      );
}

class _PreviewPaint extends CustomPainter {
  final Color ground;
  final Color ink;
  final ui.Image? image;
  final ui.Image? a;
  final ui.Image? b;
  final double split;

  const _PreviewPaint({
    required this.ground,
    required this.ink,
    required this.image,
    required this.a,
    required this.b,
    required this.split,
  });

  @override
  void paint(Canvas canvas, Size size) {
    final box = Offset.zero & size;
    canvas.drawRect(box, Paint()..color = ground);
    void draw(ui.Image picture, Rect clip) {
      canvas.save();
      canvas.clipRect(clip);
      canvas.drawImageRect(
          picture,
          Rect.fromLTWH(
              0, 0, picture.width.toDouble(), picture.height.toDouble()),
          box,
          Paint()..filterQuality = FilterQuality.medium);
      canvas.restore();
    }

    final a = this.a, b = this.b;
    if (a != null && b != null) {
      final x = size.width * split;
      draw(a, Rect.fromLTRB(0, 0, x, size.height));
      draw(b, Rect.fromLTRB(x, 0, size.width, size.height));
      canvas.drawLine(
          Offset(x, 0),
          Offset(x, size.height),
          Paint()
            ..color = ink.withValues(alpha: 0.8)
            ..strokeWidth = 1);
      return;
    }
    if (image case final image?) draw(image, box);
  }

  @override
  bool shouldRepaint(_PreviewPaint old) =>
      old.image != image ||
      old.a != a ||
      old.b != b ||
      old.split != split ||
      old.ground != ground ||
      old.ink != ink;
}
