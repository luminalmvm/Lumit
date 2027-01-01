part of 'effects_presets_panel_frb.dart';

void _inspect(BuildContext context, PresetPreviews panel, LibraryPreset item,
    bool animate,
    {ui.Image? poster}) {
  final seed = poster?.clone();
  panel.cancel();
  showLumitModal<void>(
      context: context,
      id: 'preset-preview',
      builder: (close) {
        final t = ThemeScope.of(context).theme;
        final area = MediaQuery.sizeOf(context);
        final chrome = item.usesText ? 170 : 132;
        final width =
            math.min(area.width * .88, (area.height - chrome) * 16 / 9);
        return DialogFrame(width: width.clamp(200.0, 1920.0), children: [
          dialogTitleBar(t,
              title: item.name,
              onClose: () => close(null),
              keyPrefix: 'preset-preview'),
          Padding(
              padding: dialogBodyPadding,
              child: item.kind == PresetKind.models
                  ? _ModelStandView(item: item, panel: panel, seed: seed)
                  : _PresetPreview(
                      item: item,
                      panel: panel,
                      animate: animate,
                      compare: false,
                      seed: seed,
                      large: true)),
          if (item.usesText)
            Padding(
                padding: const EdgeInsets.fromLTRB(16, 0, 16, 12),
                child: _PreviewTextField(panel.host))
        ]);
      }).whenComplete(() => seed?.dispose());
}

Widget _previewButton(
    String tip, String icon, VoidCallback? action, LumitTheme t) {
  return LumitTooltip(
      message: tip,
      child: HouseButton(
          frameless: true,
          small: true,
          padding: const EdgeInsets.all(3),
          onPressed: action,
          child: glyph.LumitIcon(icon,
              size: 13, colour: action == null ? t.textMuted : t.textPrimary)));
}

class _PreviewTextField extends StatefulWidget {
  final LumitUiState ui;
  const _PreviewTextField(this.ui);

  @override
  State<_PreviewTextField> createState() => _PreviewTextFieldState();
}

class _PreviewTextFieldState extends State<_PreviewTextField> {
  final _focus = FocusNode();
  final _limit = LengthLimitingTextInputFormatter(120);
  late final _sample = widget.ui.workspace.presetPreviewText;
  late final _controller = TextEditingController(text: _sample.value);
  Timer? _delay;

  @override
  void initState() {
    super.initState();
    _controller.addListener(_edit);
    _sample.addListener(_sync);
  }

  @override
  void dispose() {
    _delay?.cancel();
    _sample.removeListener(_sync);
    _controller.dispose();
    _focus.dispose();
    super.dispose();
  }

  void _sync() {
    if (_focus.hasFocus || _controller.text == _sample.value) return;
    _controller.text = _sample.value;
  }

  void _edit() {
    _delay?.cancel();
    if (!_focus.hasFocus || !_controller.value.composing.isCollapsed) return;
    final value = _controller.value;
    final limited = _limit.formatEditUpdate(TextEditingValue.empty, value);
    if (limited != value) {
      _controller.value = limited;
      return;
    }
    _delay = Timer(const Duration(milliseconds: 300), _apply);
  }

  void _apply() {
    _delay?.cancel();
    final text = _controller.text.trim().replaceAll(RegExp(r'\s+'), ' ');
    widget.ui.workspace.setPresetPreviewText(text);
  }

  void _finish() {
    _apply();
    _focus.unfocus();
    _controller.text = _sample.value;
  }

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    return LayoutBuilder(builder: (_, box) {
      final label = box.maxWidth >= 280;
      return Row(children: [
        if (label) ...[
          Text(l10n.presetPreviewText,
              style: t.small.copyWith(color: t.textSecondary)),
          const SizedBox(width: 8),
        ],
        Expanded(
            child: LumitTooltip(
                message: l10n.presetPreviewText,
                child: HouseTextField(
                  key: const ValueKey('preset-preview-text'),
                  controller: _controller,
                  focusNode: _focus,
                  leading: label
                      ? null
                      : glyph.LumitIcon(LumitIcons.text,
                          size: 12, colour: t.textMuted),
                  hint: l10n.presetPreviewDefault,
                  submitOnLostFocus: true,
                  onSubmitted: (_) => _finish(),
                  onCancelled: () {
                    _controller.text = _sample.value;
                    _focus.unfocus();
                  },
                ))),
        const SizedBox(width: 4),
        ValueListenableBuilder(
            valueListenable: _controller,
            builder: (_, value, __) => _previewButton(
                l10n.reset,
                LumitIcons.reset,
                value.text.isEmpty
                    ? null
                    : () {
                        _controller.clear();
                        _finish();
                      },
                t)),
      ]);
    });
  }
}

class _ListPreview extends StatefulWidget {
  final PresetPreviews panel;
  final LibraryPreset item;
  final Widget child;
  final bool compare, animate;
  const _ListPreview(
      {super.key,
      required this.panel,
      required this.item,
      required this.compare,
      required this.animate,
      required this.child});
  @override
  State<_ListPreview> createState() => _ListPreviewState();
}

class _ListPreviewState extends State<_ListPreview> {
  @override
  void dispose() {
    widget.panel.forget(this);
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    return MouseRegion(
        onEnter: (_) {
          if (widget.compare) widget.panel.hover(this, widget.item);
        },
        onExit: (_) => widget.panel.forget(this),
        child: Row(children: [
          Expanded(child: widget.child),
          _previewButton(
              l10n.presetInspect,
              LumitIcons.expand,
              () =>
                  _inspect(context, widget.panel, widget.item, widget.animate),
              t)
        ]));
  }
}

class _Audition extends StatefulWidget {
  final PresetPreviews panel;
  final LibraryPreset item;
  final Widget child;
  const _Audition(
      {super.key,
      required this.panel,
      required this.item,
      required this.child});
  @override
  State<_Audition> createState() => _AuditionState();
}

class _AuditionState extends State<_Audition> {
  @override
  void dispose() {
    widget.panel.forget(this);
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    final p = widget.panel;
    return ListenableBuilder(
        listenable: Listenable.merge(
            [p, p.host.playing, p.host.selectedLayers, p.host.timelineClipIds]),
        builder: (_, child) {
          final active = p.owns(this);
          final enabled =
              !p.host.playing.value && canApplyPreset(p.host, widget.item);
          return Column(mainAxisSize: MainAxisSize.min, children: [
            Row(children: [
              Expanded(child: widget.child),
              _previewButton(
                  active ? l10n.projectPreviewStop : l10n.presetAudition,
                  active ? LumitIcons.stop : LumitIcons.play,
                  active
                      ? p.cancel
                      : enabled
                          ? () => p.audition(this, widget.item, processed: true)
                          : null,
                  t)
            ]),
            if (active)
              Row(children: [
                for (final processed in [false, true])
                  Expanded(
                      child: HouseButton(
                          small: true,
                          frameless: p.wet != processed,
                          onPressed: () => p.audition(this, widget.item,
                              processed: processed),
                          child: Text(
                              processed ? l10n.presetWet : l10n.presetDry,
                              maxLines: 1,
                              overflow: TextOverflow.ellipsis)))
              ])
          ]);
        });
  }
}

class _PresetPreview extends StatefulWidget {
  final PresetPreviews panel;
  final LibraryPreset item;
  final bool animate, compare, picked, favourite, large;
  final VoidCallback? star;
  final ui.Image? seed;
  const _PresetPreview(
      {super.key,
      required this.item,
      required this.panel,
      required this.animate,
      required this.compare,
      this.seed,
      this.large = false,
      this.picked = false,
      this.favourite = false,
      this.star});
  @override
  State<_PresetPreview> createState() => _PresetPreviewState();
}

class _PresetPreviewState extends State<_PresetPreview> {
  Timer? _loop, _resize;
  int _edge = -1;
  int _pending = -1;
  int _posterEdge = -1;

  void _measure(double width, double density) {
    final pixels = width * density;
    final oversample = widget.item.usesText ? 3 : 2;
    final edge =
        widget.large ? 0 : (pixels * oversample / 64).ceil().clamp(2, 30) * 64;
    if (_pending == edge) return;
    _pending = edge;
    _resize?.cancel();
    void change() {
      if (!mounted || _pending != edge || edge == _edge) return;
      _edge = edge;
      _refresh();
    }

    if (_edge < 0) {
      WidgetsBinding.instance.addPostFrameCallback((_) => change());
    } else {
      _resize = Timer(const Duration(milliseconds: 125), change);
    }
  }

  bool get _model => widget.item.kind == PresetKind.models;
  int get _steps => _model ? _turnFrames : 24;

  Future<ui.Image?> _modelPicture(bool turn) async {
    final drawn = await modelPreview(path: widget.item.path!, turn: turn);
    if (drawn == null) return null;
    final made = Completer<ui.Image>();
    ui.decodeImageFromPixels(drawn.rgba, drawn.width, drawn.height,
        ui.PixelFormat.rgba8888, made.complete);
    return made.future;
  }

  double? _position;
  bool _over = false, _failed = false;
  ui.Image? _poster, _strip;
  final _images = <int, ui.Image>{};
  PresetSample? _sample;
  List<double>? _curve;
  PreviewGraph? _graph;
  int _display = -1;
  int _wanted = -1;
  bool _loading = false;
  int _step = 0;
  bool get _moving => widget.item.moving && widget.animate;
  bool get _playing => widget.panel.host.playing.value;
  @override
  void initState() {
    super.initState();
    if (widget.large) {
      _over = true;
      widget.panel.inspect(this);
    }
    widget.panel.host.playing.addListener(_playback);
    if (widget.item.usesText) _phrase.addListener(_refresh);
  }

  ValueNotifier<String> get _phrase =>
      widget.panel.host.workspace.presetPreviewText;
  String get _text => widget.item.usesText ? _phrase.value : '';

  void _refresh() {
    _failed = false;
    _posterEdge = -1;
    _reset();
    _request();
    if (_over) _start();
    setState(() {});
  }

  @override
  void didUpdateWidget(_PresetPreview old) {
    super.didUpdateWidget(old);
    if (old.panel.host != widget.panel.host) {
      old.panel.host.playing.removeListener(_playback);
      widget.panel.host.playing.addListener(_playback);
    }
    if (old.item.usesText != widget.item.usesText ||
        old.panel.host != widget.panel.host) {
      if (old.item.usesText) {
        old.panel.host.workspace.presetPreviewText.removeListener(_refresh);
      }
      if (widget.item.usesText) _phrase.addListener(_refresh);
      _refresh();
    }
    if (_over && widget.animate != old.animate) {
      _reset();
      if (_moving) {
        WidgetsBinding.instance.addPostFrameCallback((_) {
          if (mounted && _over) _start();
        });
      }
    }
  }

  void _playback() {
    if (_playing) {
      _reset();
      if (mounted) setState(() {});
    } else {
      _request();
      if (_over) _start();
    }
  }

  void _start() {
    if (!_moving ||
        !_over ||
        _playing ||
        ThemeScope.of(context).motion.loop.isStill ||
        _failed) {
      return;
    }
    _loop?.cancel();
    final duration = switch (widget.item.kind) {
      PresetKind.transitions => 1000,
      PresetKind.models => 2400,
      _ => 2000
    };
    _loop = Timer.periodic(Duration(milliseconds: duration ~/ _steps), (timer) {
      if (_loading || _playing || !TickerMode.valuesOf(context).enabled) return;
      _position = (_step++ % _steps) / (_steps - 1);
      _request();
      setState(() {});
    });
  }

  void _request() {
    if (widget.item.kind == PresetKind.palettes) return;
    if (_loading || _failed || _playing || _edge < 0) return;
    final frame = _position == null ? -1 : widget.item.sampleFrame(_position!);
    if (frame < 0 &&
        ((_poster != null && _posterEdge == _edge) ||
            _curve != null ||
            _graph != null)) {
      return;
    }
    if (frame >= 0 && (_strip != null || _curve != null)) return;
    if (_images.containsKey(frame)) {
      _display = frame;
      return;
    }
    _wanted = frame;
    widget.panel.schedule(this, _load, priority: _over || widget.large);
  }

  Future<void> _load() async {
    if (!mounted) return;
    _loading = true;
    final frame = _wanted;
    ui.Image? picture;
    final p = widget.item;
    final edge = _edge;
    final text = _text;
    final template = p.template;
    var embedded = template != null &&
        template.previewStart != null &&
        edge > 0 &&
        edge <= (frame < 0 ? 640 : 320);
    try {
      if (_model) {
        picture = await _modelPicture(frame >= 0);
      } else if (embedded) {
        picture = await decodeAssetTile(frame < 0
            ? await templatePoster(path: template.path)
            : await templatePreview(path: template.path));
      }
      final path = p.file?.path;
      if (text.isEmpty &&
          frame < 0 &&
          (!widget.large || p.group == 'Visualisers') &&
          p.builtIn &&
          path != null &&
          path.endsWith('.lumfx')) {
        final poster = File(path.replaceFirst(RegExp(r'\.lumfx$'), '.jpg'));
        if (await poster.exists()) {
          try {
            picture = await decodeAssetTile(await poster.readAsBytes());
          } on FileSystemException {
            picture = null;
          }
        }
      }
      if (picture == null && !_model) {
        embedded = false;
        final sample = _sample ??= PresetSample(p, edge, text: text);
        picture = await sample.image(frame < 0 ? p.posterFrame(text) : frame);
        _curve = sample.curve;
        _graph = sample.graph;
      }
    } catch (_) {
      picture = null;
    } finally {
      _loading = false;
    }
    if (!mounted) {
      picture?.dispose();
      return;
    }
    if (edge != _edge || text != _text) {
      picture?.dispose();
      _sample?.dispose();
      _sample = null;
      _request();
      return;
    }
    if (picture == null && _model && frame >= 0) {
      _loop?.cancel();
      setState(() => _position = null);
      return;
    }
    if (picture == null && _graph == null && _curve == null) {
      _curve = (p.data?['samples'] as List?)
          ?.whereType<num>()
          .map((v) => v.toDouble())
          .toList();
      _failed = true;
      _loop?.cancel();
    }
    if (frame < 0) {
      _poster?.dispose();
      _poster = picture;
      _posterEdge = edge;
    } else if (_position == null) {
      picture?.dispose();
    } else if (embedded || _model) {
      _strip = picture;
    } else if (picture != null) {
      final bytes = picture.width * picture.height * 4;
      final budget = widget.large ? 32 << 20 : 6 << 20;
      final limit = (budget ~/ bytes).clamp(1, 24);
      if (_images.length >= limit) {
        _images.remove(_images.keys.first)?.dispose();
      }
      _images[frame] = picture;
      _display = frame;
    }
    if (!_over) {
      _sample?.dispose();
      _sample = null;
    }
    setState(() {});
    if ((_position == null) != (frame < 0) ||
        (_position != null &&
            frame >= 0 &&
            frame != p.sampleFrame(_position!))) {
      _request();
    }
  }

  void _reset() {
    _position = null;
    _step = 0;
    _loop?.cancel();
    _display = -1;
    for (final image in _images.values) {
      image.dispose();
    }
    _images.clear();
    _strip?.dispose();
    _strip = null;
    if (!_loading) {
      _sample?.dispose();
      _sample = null;
    }
  }

  @override
  void dispose() {
    _resize?.cancel();
    widget.panel.host.playing.removeListener(_playback);
    if (widget.item.usesText) _phrase.removeListener(_refresh);
    widget.panel.forget(this);
    _reset();
    _sample?.dispose();
    _poster?.dispose();
    super.dispose();
  }

  Widget _face(LumitTheme t) {
    if (widget.item.kind == PresetKind.palettes) {
      return Row(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            for (final c in presetColours(widget.item))
              Expanded(
                  child: ColoredBox(
                      color: PickedColour(c.r, c.g, c.b).clipped)),
          ]);
    }
    final template = widget.item.template;
    if (_strip != null && _model && _position != null) {
      return CustomPaint(
          painter: _TurnPainter(
              _strip!, (_position! * (_turnFrames - 1)).round()));
    }
    if (_strip != null && template != null && _position != null) {
      final shape =
          template.height > 0 ? template.width / template.height : 16 / 9;
      final frames =
          math.max(1, (_strip!.width / (_strip!.height * shape)).round());
      return CustomPaint(
          painter: AssetFramePainter(
              picture: _strip,
              frame: (_position! * (frames - 1)).round(),
              frames: frames));
    }
    final picture = _images[_display] ?? _poster ?? widget.seed;
    if (picture != null) {
      return RawImage(
          image: picture,
          fit: BoxFit.contain,
          filterQuality: FilterQuality.medium);
    }
    final curve = _curve;
    if (curve != null && curve.length > 1) {
      return Padding(
          padding: const EdgeInsets.all(12),
          child: CustomPaint(
              painter: _PresetCurve(
                  curve, _position ?? .5, t.textSecondary, t.m.drop)));
    }
    if (_graph case final g? when g.boxes.isNotEmpty) {
      return Padding(
          padding: const EdgeInsets.all(10),
          child: CustomPaint(painter: _NodeSample(g, t)));
    }
    if (widget.item.data?['code'] case final String code) {
      return Padding(
          padding: const EdgeInsets.all(8),
          child: Center(
              child: Text(code,
                  style: t.small,
                  maxLines: widget.large ? 10 : 3,
                  overflow: TextOverflow.ellipsis)));
    }
    return Center(
        child: _failed && widget.large
            ? Text(l10n.presetPreviewFailed, style: t.small)
            : glyph.LumitIcon(widget.item.kind.icon,
                size: 21, colour: t.textMuted));
  }

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    final density = MediaQuery.devicePixelRatioOf(context);
    return AspectRatio(
        aspectRatio: 16 / 9,
        child: LayoutBuilder(builder: (_, box) {
          _measure(box.maxWidth, density);
          return MouseRegion(
              onEnter: (_) {
                setState(() => _over = true);
                if (widget.compare) widget.panel.hover(this, widget.item);
                _request();
                _start();
              },
              onHover: (event) {
                if (!_moving || _playing || event.delta.dx.abs() < 1) return;
                _loop?.cancel();
                setState(() => _position =
                    (event.localPosition.dx / context.size!.width).clamp(0, 1));
                _step = (_position! * (_steps - 1)).round();
                _request();
                _loop = Timer(const Duration(milliseconds: 700), _start);
              },
              onExit: (_) {
                if (widget.large) {
                  _start();
                  return;
                }
                widget.panel.forget(this);
                setState(() {
                  _over = false;
                  _reset();
                });
                _request();
              },
              child: Container(
                  clipBehavior: Clip.antiAlias,
                  decoration: BoxDecoration(
                      color: switch (widget.item.kind) {
                        _ when widget.item.usesText => t.surface1,
                        PresetKind.models => t.surface3,
                        _ => t.viewerSurround,
                      },
                      borderRadius: BorderRadius.circular(t.tokens.rMd)),
                  foregroundDecoration: BoxDecoration(
                      borderRadius: BorderRadius.circular(t.tokens.rMd),
                      border: Border.all(
                          color: widget.picked
                              ? t.m.inkAt(.75)
                              : _over
                                  ? t.hairlineStrong
                                  : t.hairline,
                          width: widget.picked ? 1.5 : 1)),
                  child: Stack(fit: StackFit.expand, children: [
                    if (!_model && (_poster != null ||
                        widget.seed != null ||
                        _strip != null ||
                        _images.isNotEmpty))
                      LayoutBuilder(builder: (_, box) {
                        final bounds = box.biggest;
                        final image = _images[_display] ??
                            _poster ??
                            _strip ??
                            widget.seed!;
                        final template = widget.item.template;
                        final source = template == null
                            ? Size(
                                image.width.toDouble(), image.height.toDouble())
                            : Size(template.width.toDouble(),
                                template.height.toDouble());
                        final fit = applyBoxFit(BoxFit.contain, source, bounds);
                        return CustomPaint(
                            painter: TransparencyGridPainter(
                                t,
                                Alignment.center.inscribe(
                                    fit.destination, Offset.zero & bounds)));
                      }),
                    _face(t),
                    if (_position != null)
                      Align(
                          alignment: Alignment.bottomLeft,
                          child: FractionallySizedBox(
                              widthFactor: _position,
                              child: SizedBox(
                                  height: 2,
                                  child: ColoredBox(color: t.textPrimary)))),
                    if (_over && !widget.large)
                      PositionedDirectional(
                          start: 3,
                          top: 3,
                          child: DecoratedBox(
                              decoration: BoxDecoration(
                                  color: t.viewerSurround,
                                  borderRadius:
                                      BorderRadius.circular(t.tokens.rAction)),
                              child: _previewButton(
                                  l10n.presetInspect,
                                  LumitIcons.expand,
                                  () => _inspect(context, widget.panel,
                                      widget.item, widget.animate,
                                      poster: _images[_display] ?? _poster),
                                  t))),
                    if (widget.star != null && (_over || widget.favourite))
                      PositionedDirectional(
                          top: 2,
                          end: 2,
                          child: _star(context,
                              on: widget.favourite,
                              hovered: _over,
                              onToggle: widget.star!,
                              name: 'template-star-${widget.item.path}'))
                  ])));
        }));
  }
}

const _turnFrames = 48, _turnAcross = 8;

class _TurnPainter extends CustomPainter {
  final ui.Image sheet;
  final int step;
  const _TurnPainter(this.sheet, this.step);

  @override
  void paint(Canvas canvas, Size size) {
    final cell = Size(sheet.width / _turnAcross,
        sheet.height / (_turnFrames / _turnAcross).ceil());
    final from = Offset((step % _turnAcross) * cell.width,
            (step ~/ _turnAcross) * cell.height) &
        cell;
    final fit = applyBoxFit(BoxFit.contain, cell, size);
    canvas.drawImageRect(
        sheet,
        from,
        Alignment.center.inscribe(fit.destination, Offset.zero & size),
        Paint()..filterQuality = FilterQuality.medium);
  }

  @override
  bool shouldRepaint(_TurnPainter old) =>
      old.sheet != sheet || old.step != step;
}

class _NodeSample extends CustomPainter {
  final PreviewGraph graph;
  final LumitTheme theme;
  const _NodeSample(this.graph, this.theme);
  @override
  void paint(Canvas canvas, Size size) {
    final bounds = graph.boxes.reduce((a, b) => a.expandToInclude(b));
    if (bounds.isEmpty || size.isEmpty) return;
    final scale =
        math.min(size.width / bounds.width, size.height / bounds.height);
    canvas.translate(size.width / 2, size.height / 2);
    canvas.scale(scale);
    canvas.translate(-bounds.center.dx, -bounds.center.dy);
    final pen = Paint()
      ..color = theme.textSecondary
      ..strokeWidth = 1.2 / scale
      ..style = PaintingStyle.stroke;
    for (final (a, b) in graph.wires) {
      final mid = (a.dx + b.dx) / 2;
      canvas.drawPath(
          Path()
            ..moveTo(a.dx, a.dy)
            ..cubicTo(mid, a.dy, mid, b.dy, b.dx, b.dy),
          pen);
    }
    for (final r in graph.boxes) {
      final rect = RRect.fromRectAndRadius(r, const Radius.circular(12));
      canvas.drawRRect(rect, Paint()..color = theme.hairlineStrong);
      canvas.drawRRect(rect, pen);
      canvas.drawLine(
          r.topLeft + Offset(10, r.height * .25),
          r.topRight + Offset(-10, r.height * .25),
          Paint()
            ..color = theme.m.drop
            ..strokeWidth = 2 / scale);
    }
  }

  @override
  bool shouldRepaint(_NodeSample old) =>
      old.graph != graph || old.theme != theme;
}
