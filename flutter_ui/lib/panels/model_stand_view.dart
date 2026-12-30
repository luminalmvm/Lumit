part of 'effects_presets_panel_frb.dart';

class _ModelStandView extends StatefulWidget {
  final LibraryPreset item;
  final PresetPreviews panel;
  final ui.Image? seed;
  const _ModelStandView({required this.item, required this.panel, this.seed});
  @override
  State<_ModelStandView> createState() => _ModelStandViewState();
}

class _ModelStandViewState extends State<_ModelStandView> {
  static const _movingEdge = 960, _mostEdge = 1920;
  static const _keyTurn = 15.0;
  ModelStand? _stand;
  ui.Image? _picture;
  Timer? _rest;
  double _turn = 0, _tip = 0, _zoom = 1;
  int _edge = 0;
  bool _drawing = false, _again = false, _still = true, _failed = false;
  bool _opened = false;
  bool get _playing => widget.panel.host.playing.value;

  @override
  void initState() {
    super.initState();
    widget.panel.inspect(this);
    widget.panel.host.playing.addListener(_wake);
    _wake();
  }

  void _wake() {
    if (_playing) return;
    if (_opened) {
      _draw();
      return;
    }
    _opened = true;
    _open();
  }

  Future<void> _open() async {
    ModelStand? stand;
    try {
      stand = await openModelStand(path: widget.item.path!);
    } catch (_) {
      stand = null;
    }
    if (!mounted) {
      stand?.dispose();
      return;
    }
    _stand = stand;
    if (stand == null) {
      setState(() => _failed = true);
    } else {
      _draw();
    }
  }

  Future<void> _draw() async {
    final stand = _stand;
    if (stand == null || _edge == 0 || _playing) return;
    if (_drawing) {
      _again = true;
      return;
    }
    _drawing = true;
    ui.Image? made;
    do {
      _again = false;
      try {
        final drawn = await stand.picture(
            turn: _turn,
            tip: _tip,
            zoom: _zoom,
            edge: _still ? _edge : math.min(_edge, _movingEdge));
        if (drawn != null) {
          final done = Completer<ui.Image>();
          ui.decodeImageFromPixels(drawn.rgba, drawn.width, drawn.height,
              ui.PixelFormat.rgba8888, done.complete);
          made = await done.future;
        }
      } catch (_) {
        made = null;
      }
      if (!mounted) {
        made?.dispose();
        stand.dispose();
        return;
      }
      if (made case final picture?) {
        setState(() {
          _picture?.dispose();
          _picture = picture;
        });
      } else if (_picture == null) {
        setState(() => _failed = true);
      }
      made = null;
    } while (_again && !_playing);
    _drawing = false;
  }

  void _pose({double turn = 0, double tip = 0, double zoom = 1}) {
    _turn = (_turn + turn) % 360;
    _tip = (_tip + tip).clamp(-90.0, 90.0);
    _zoom = (_zoom * zoom).clamp(.5, 4.0);
    _still = false;
    _rest?.cancel();
    _rest = Timer(const Duration(milliseconds: 150), () {
      _still = true;
      _draw();
    });
    _draw();
  }

  void _reset() {
    _turn = 0;
    _tip = 0;
    _zoom = 1;
    _draw();
  }

  KeyEventResult _key(FocusNode _, KeyEvent event) {
    final keys = HardwareKeyboard.instance;
    if (event is KeyUpEvent || keys.isMetaPressed || keys.isControlPressed) {
      return KeyEventResult.ignored;
    }
    switch (event.logicalKey) {
      case LogicalKeyboardKey.arrowLeft:
        _pose(turn: _keyTurn);
      case LogicalKeyboardKey.arrowRight:
        _pose(turn: -_keyTurn);
      case LogicalKeyboardKey.arrowUp:
        _pose(tip: -_keyTurn);
      case LogicalKeyboardKey.arrowDown:
        _pose(tip: _keyTurn);
      case LogicalKeyboardKey.equal ||
            LogicalKeyboardKey.add ||
            LogicalKeyboardKey.numpadAdd:
        _pose(zoom: 1.2);
      case LogicalKeyboardKey.minus || LogicalKeyboardKey.numpadSubtract:
        _pose(zoom: 1 / 1.2);
      case LogicalKeyboardKey.home:
        _reset();
      default:
        return KeyEventResult.ignored;
    }
    return KeyEventResult.handled;
  }

  @override
  void dispose() {
    widget.panel.host.playing.removeListener(_wake);
    widget.panel.forget(this);
    _rest?.cancel();
    _picture?.dispose();
    if (!_drawing) _stand?.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    final density = MediaQuery.devicePixelRatioOf(context);
    return Semantics(
        image: true,
        label: widget.item.name,
        child: Focus(
            autofocus: true,
            onKeyEvent: _key,
            child: Builder(builder: (context) => _view(context, t, density))));
  }

  Widget _view(BuildContext context, LumitTheme t, double density) {
    final focused = Focus.of(context).hasFocus &&
        FocusManager.instance.highlightMode == FocusHighlightMode.traditional;
    return AspectRatio(
        aspectRatio: 16 / 9,
        child: LayoutBuilder(builder: (_, box) {
          final edge = (box.maxWidth * density).round().clamp(64, _mostEdge);
          if (edge != _edge) {
            _edge = edge;
            WidgetsBinding.instance.addPostFrameCallback((_) {
              if (mounted) _draw();
            });
          }
          final degrees = 270 / math.max(1.0, box.maxWidth);
          final picture = _picture ?? widget.seed;
          return MouseRegion(
              cursor: SystemMouseCursors.grab,
              child: Listener(
                  behavior: HitTestBehavior.opaque,
                  onPointerSignal: (event) {
                    if (event is PointerScrollEvent) {
                      _pose(zoom: math.exp(-event.scrollDelta.dy / 400));
                    }
                  },
                  onPointerPanZoomStart: (_) => _pinch = 1,
                  onPointerPanZoomUpdate: (event) {
                    final by = event.scale / _pinch;
                    _pinch = event.scale;
                    _pose(zoom: by * math.exp(event.localPanDelta.dy / 400));
                  },
                  child: GestureDetector(
                      supportedDevices: const {
                        PointerDeviceKind.mouse,
                        PointerDeviceKind.touch,
                        PointerDeviceKind.stylus,
                        PointerDeviceKind.invertedStylus,
                      },
                      dragStartBehavior: DragStartBehavior.down,
                      onDoubleTap: _reset,
                      onPanUpdate: (event) => _pose(
                          turn: -event.delta.dx * degrees,
                          tip: event.delta.dy * degrees),
                      child: Container(
                          clipBehavior: Clip.antiAlias,
                          decoration: BoxDecoration(
                              color: t.surface3,
                              borderRadius:
                                  BorderRadius.circular(t.tokens.rMd),
                              border: Border.all(color: t.hairline)),
                          foregroundDecoration: focused
                              ? t.m.focusRing(
                                  radius: t.tokens.rMd, inset: true)
                              : null,
                          child: picture != null
                              ? RawImage(
                                  image: picture,
                                  fit: BoxFit.contain,
                                  filterQuality: FilterQuality.medium)
                              : Center(
                                  child: _failed
                                      ? Text(l10n.presetPreviewFailed,
                                          style: t.small)
                                      : glyph.LumitIcon(PresetKind.models.icon,
                                          size: 21,
                                          colour: t.textMuted))))));
        }));
  }

  double _pinch = 1;
}
