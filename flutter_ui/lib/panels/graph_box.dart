part of 'graph_editor_frb.dart';

const double _boxGrab = 10;

const double _cornerGrab = 12;
const double _cornerGap = 12;
const double _cornerMark = 5;
const double _pivotGrab = 24;

const double _pivotRoom = 40;

typedef _KeyBox = ({
  Rect rect,
  int count,
  double first,
  double last,
  double low,
  double high,
});

typedef _BoxPivot = ({double frame, double value, Set<String> keys});

class _BoxDrag {
  final int x, y;
  final bool skewing;
  final double fromFrame, fromValue;
  final double atFrame, atValue;

  Offset travel = Offset.zero;

  _BoxDrag({
    required this.x,
    required this.y,
    required this.skewing,
    required this.fromFrame,
    required this.fromValue,
    required this.atFrame,
    required this.atValue,
  });

  bool get corner => x != 0 && y != 0;
}

extension _GraphBox on GraphEditorFrbState {
  _KeyBox? _boxOf((double, double) range, double height) {
    if (widget.lens != GraphLens.value) return null;
    var left = double.infinity, right = -double.infinity;
    var top = double.infinity, bottom = -double.infinity;
    var first = double.infinity, last = -double.infinity;
    var low = double.infinity, high = -double.infinity;
    var count = 0;
    for (final channel in _channels) {
      final keys = _shownKeys(channel);
      for (var i = 0; i < keys.length; i++) {
        if (!widget.selectedKeys.contains('${channel.id}#$i')) continue;
        final point = _keyPoint(channel, i, range, height, isOut: true);
        final frame = _at(channel, keys[i]);
        count++;
        if (point.dx < left) left = point.dx;
        if (point.dx > right) right = point.dx;
        if (point.dy < top) top = point.dy;
        if (point.dy > bottom) bottom = point.dy;
        if (frame < first) first = frame;
        if (frame > last) last = frame;
        if (channel.isPath) continue;
        final value = keys[i].value;
        if (value < low) low = value;
        if (value > high) high = value;
      }
    }
    if (!KeyBlock.isBlock(count) || !left.isFinite || !top.isFinite) {
      return null;
    }
    return (
      rect: Rect.fromLTRB(left, top, right, bottom),
      count: count,
      first: first,
      last: last,
      low: low.isFinite ? low : 0,
      high: high.isFinite ? high : 0,
    );
  }

  _BoxPivot? get _pivotNow => switch (_pivot) {
        final p? when setEquals(p.keys, widget.selectedKeys) => p,
        _ => null,
      };

  KeyWarp? get _activeWarp => switch (_boxDrag) {
        final drag? => _boxWarp(drag, _range(), _paneSize.height),
        null => null,
      };

  KeyWarp _boxWarp(_BoxDrag drag, (double, double) range, double height) {
    final perFrame = widget.axis.perFrame;
    final perPixel = height <= 0 ? 0.0 : (range.$2 - range.$1) / height;
    final d = drag.travel;
    final frames = drag.fromFrame - drag.atFrame;
    final values = drag.fromValue - drag.atValue;
    if (drag.skewing) {
      return KeyWarp(
        atFrame: drag.atFrame,
        atValue: drag.atValue,
        skew: frames == 0 ? 0 : -d.dy * perPixel / frames,
      );
    }
    final (time, value) = cornerScale(
      reach: (
        drag.x == 0 ? 0 : frames * perFrame,
        drag.y == 0 || perPixel == 0 ? 0 : -values / perPixel,
      ),
      travel: (d.dx, d.dy),
      perFrame: perFrame,
      even: drag.corner && HardwareKeyboard.instance.isShiftPressed,
    );
    return KeyWarp(
      atFrame: drag.atFrame,
      atValue: drag.atValue,
      time: time,
      value: value,
    );
  }

  _KeyMove _warpMove(KeyWarp warp) {
    final drag = _boxDrag;
    final round = drag != null &&
        !drag.corner &&
        !drag.skewing &&
        HardwareKeyboard.instance.isShiftPressed;
    return (channel, frame, value) {
      var f = frame, v = value;
      if (warp.time != 1) {
        f = warp.frameOf(frame);
        if (widget.magnet || round) f = f.roundToDouble();
        f = f.clamp(0.0, widget.frames.toDouble());
      }
      if ((warp.value != 1 || warp.skew != 0) && !channel.isPath) {
        v = warp.valueOf(frame, value);
        if (round) v = v.roundToDouble();
      }
      return (f, v);
    };
  }

  BridgeSideInterp _warped(KeyWarp? warp, BridgeSideInterp side,
          {required bool timeOnly, double slope = 1}) =>
      warp?.sideOf(side, fps: widget.fps / slope, timeOnly: timeOnly) ?? side;

  BridgeScalar Function(BridgeScalar)? _warpedHalf(
      KeyWarp? warp, Set<double> moved) {
    if (warp == null || warp.skew != 0) return null;
    return (scalar) => switch (scalar) {
          BridgeScalar_Keyframed(:final field0) => BridgeScalar.keyframed([
              for (final k in field0)
                if (moved.contains(rationalSeconds(k.time)))
                  BridgeKeyframe(
                    time: k.time,
                    value: k.value,
                    interpIn: _warped(warp, k.interpIn, timeOnly: false),
                    interpOut: _warped(warp, k.interpOut, timeOnly: false),
                  )
                else
                  k,
            ]),
          _ => scalar,
        };
  }

  void _startBoxDrag(_KeyBox box, int x, int y) {
    final pivot = _pivotNow;
    setState(() {
      _moveMates = rowMatesOf(widget.channels, widget.selectedKeys);
      _boxDrag = _BoxDrag(
        x: x,
        y: y,
        skewing: y == 0 &&
            Provider.of<LumitUiState>(context, listen: false)
                .keymap
                .breakHandlesHeld,
        fromFrame: x < 0 ? box.first : box.last,
        fromValue: y < 0 ? box.high : box.low,
        atFrame: pivot?.frame ?? (x < 0 ? box.last : box.first),
        atValue: pivot?.value ?? (y < 0 ? box.low : box.high),
      );
      _frozen = _range();
    });
    _escape.begin(_abandonDrag);
  }

  void _moveBoxDrag(Offset by) {
    if (!_escape.running) return;
    setState(() => _boxDrag?.travel += by);
    if (_activeWarp case final warp?) {
      _previewDrag(_editsFor(_warpMove(warp), warp: warp).$1);
    }
  }

  void _commitBoxDrag() {
    final drag = _boxDrag, warp = _activeWarp;
    final commit = _escape.end();
    final landed = commit && drag != null && drag.travel != Offset.zero
        ? _editsFor(_warpMove(warp!), warp: warp)
        : null;
    setState(() {
      _boxDrag = null;
      _frozen = null;
    });
    _preview.cancel();
    if (landed != null) _landWarp(landed);
  }

  void _landWarp((Map<GraphChannel, BridgeScalar>, Set<String>) landed) {
    final (edits, picks) = landed;
    if (edits.isEmpty) return;
    final pivot = _pivotNow;
    commitChannelEdits(edits);
    widget.selectedKeys
      ..clear()
      ..addAll(picks);
    if (pivot != null) {
      _pivot = (frame: pivot.frame, value: pivot.value, keys: {...picks});
    }
    widget.onSelectionChanged();
  }

  bool get _canFlip =>
      widget.lens == GraphLens.value &&
      _boxOf(_range(), _paneSize.height) != null;

  void _movePivot(
      _KeyBox box, Offset to, (double, double) range, double height) {
    if (!_escape.running) return;
    var at = to;
    if (!snapSuspended(controlPressed: ctrlHeld())) {
      final r = box.rect;
      at = snapViewerDrag(
            box: Rect.zero,
            points: [to],
            delta: Offset.zero,
            verticals: [r.left, r.center.dx, r.right],
            horizontals: [r.top, r.center.dy, r.bottom],
          ).delta +
          to;
    }
    setState(() => _pivot = (
          frame: widget.axis.frameAtExact(at.dx),
          value: _valueAt(at.dy, range, height),
          keys: {...widget.selectedKeys},
        ));
  }

  void _showBoxMenu(Offset position) => showMenuAt<Object>(
        context: context,
        position: position,
        width: _menuWidth,
        rows: (close) => [
          _tickRow(close, l10n.graphFlipValues, _canFlip ? flipValues : null,
              action: 'graph.flip', keyName: 'graph-box-menu-flip'),
          _tickRow(close, l10n.easingReverse, _reverseSelection,
              action: 'graph.reverse', keyName: 'graph-box-menu-reverse'),
          const MenuDivider(),
          _tickRow(close, l10n.graphCentrePivot,
              _pivotNow == null ? null : () => setState(() => _pivot = null),
              keyName: 'graph-box-menu-centre'),
        ],
      );

  void _reverseSelection() {
    asOneUndoStep(
        _project,
        () => reverseSelection(
              channels: _channels,
              selectedKeys: widget.selectedKeys,
              fps: widget.fps,
              fpsNum: widget.fpsNum,
              fpsDen: widget.fpsDen,
              about: pivotFrame,
            ));
    widget.onSelectionChanged();
  }

  List<Widget> _transformBox(
      LumitTheme t, (double, double) range, double height, double paneWidth) {
    final box = _boxOf(range, height);
    if (box == null) return const [];
    final r = box.rect;
    final live = _boxDrag;
    final keymap = Provider.of<LumitUiState>(context, listen: false).keymap;
    final skewKey = switch (keymap.breakHandles) {
      BridgeHandleModifier.alt => l10n.keymapWheelAlt,
      BridgeHandleModifier.ctrl => l10n.keymapWheelCtrl,
    };
    return [
      Positioned(
        key: const ValueKey<String>('graph-transform-box'),
        left: r.left,
        top: r.top,
        width: r.width,
        height: r.height,
        child: IgnorePointer(
          child: DecoratedBox(
            decoration: BoxDecoration(border: Border.all(color: t.textPrimary)),
          ),
        ),
      ),
      for (final (name, x, y) in const [
        ('left', -1, 0),
        ('right', 1, 0),
        ('top', 0, -1),
        ('bottom', 0, 1),
      ])
        _boxEdge(box, 'graph-box-$name', x, y,
            tip: x == 0 ? null : l10n.graphBoxSideTip(skewKey)),
      for (final (name, x, y) in const [
        ('top-left', -1, -1),
        ('top-right', 1, -1),
        ('bottom-left', -1, 1),
        ('bottom-right', 1, 1),
      ])
        _boxCorner(t, box, 'graph-box-$name', x, y, height, paneWidth),
      if (r.width >= _pivotRoom || r.height >= _pivotRoom || _pivotNow != null)
        _pivotHandle(t, box, range, height),
      Positioned(
        key: const ValueKey<String>('graph-box-badge'),
        left: r.right + 6,
        top: r.top - 1,
        child: IgnorePointer(
          child: Container(
            padding: const EdgeInsets.symmetric(horizontal: 4, vertical: 1),
            decoration: BoxDecoration(
              color: t.m.raised,
              borderRadius: BorderRadius.circular(t.tokens.rSm),
            ),
            child: Text(
              l10n.keyBlockBadge(
                  box.count,
                  KeyBlock(first: box.first, last: box.last, count: box.count)
                      .spanFrames),
              style: t.mono.copyWith(fontSize: 9, color: t.textPrimary),
            ),
          ),
        ),
      ),
      if (live != null)
        Positioned(
          key: const ValueKey<String>('graph-box-hint'),
          left: r.left + 8 + 132 > paneWidth ? r.left - 8 - 132 : r.left + 8,
          top: r.bottom + 4,
          child: IgnorePointer(
            child: HintPill(
              text: l10n.graphBoxHint(
                box.first.round(),
                box.last.round(),
                graphNumberText(_valueAt(r.bottom, range, height)),
                graphNumberText(_valueAt(r.top, range, height)),
              ),
            ),
          ),
        ),
    ];
  }

  Widget _boxEdge(_KeyBox box, String name, int x, int y, {String? tip}) {
    final r = box.rect;
    return _boxGrip(
      box,
      name,
      x,
      y,
      area: Rect.fromCenter(
        center: Offset(
          x == 0 ? r.center.dx : (x < 0 ? r.left : r.right),
          y == 0 ? r.center.dy : (y < 0 ? r.top : r.bottom),
        ),
        width: x == 0 ? math.max(r.width, _boxGrab) : _boxGrab,
        height: y == 0 ? math.max(r.height, _boxGrab) : _boxGrab,
      ),
      cursor: x == 0
          ? SystemMouseCursors.resizeUpDown
          : SystemMouseCursors.resizeLeftRight,
      tip: tip,
    );
  }

  Widget _boxCorner(LumitTheme t, _KeyBox box, String name, int x, int y,
      double height, double paneWidth) {
    final r = box.rect;
    double within(double v, double from, double size) => v.clamp(
        from + _cornerGrab / 2,
        math.max(from + _cornerGrab / 2, from + size - _cornerGrab / 2));
    final edge = x < 0 ? r.left : r.right;
    final left = _viewportLeft, width = _viewportWidth(paneWidth);
    final inView = edge >= left && edge <= left + width;
    return _boxGrip(
      box,
      name,
      x,
      y,
      area: Rect.fromCenter(
        center: Offset(
          within(edge + x * _cornerGap, inView ? left : 0,
              inView ? width : paneWidth),
          within((y < 0 ? r.top : r.bottom) + y * _cornerGap, 0, height),
        ),
        width: _cornerGrab,
        height: _cornerGrab,
      ),
      cursor: x == y
          ? SystemMouseCursors.resizeUpLeftDownRight
          : SystemMouseCursors.resizeUpRightDownLeft,
      tip: l10n.graphBoxCornerTip,
      child: Center(
        child: SizedBox.square(
          dimension: _cornerMark,
          child: ColoredBox(color: t.textPrimary),
        ),
      ),
    );
  }

  Widget _boxGrip(
    _KeyBox box,
    String name,
    int x,
    int y, {
    required Rect area,
    required MouseCursor cursor,
    String? tip,
    Widget? child,
  }) {
    final grip = MouseRegion(
      cursor: cursor,
      child: GestureDetector(
        key: ValueKey<String>(name),
        behavior: HitTestBehavior.opaque,
        supportedDevices: dragDevices,
        dragStartBehavior: DragStartBehavior.down,
        onSecondaryTapUp: (d) => _showBoxMenu(d.globalPosition),
        onPanStart: (_) => _startBoxDrag(box, x, y),
        onPanUpdate: (d) => _moveBoxDrag(d.delta),
        onPanEnd: (_) => _commitBoxDrag(),
        onPanCancel: () {
          _escape.end();
          _abandonDrag();
        },
        child: child ?? const SizedBox.expand(),
      ),
    );
    return Positioned.fromRect(
      rect: area,
      child: tip == null ? grip : LumitTooltip(message: tip, child: grip),
    );
  }

  Widget _pivotHandle(
      LumitTheme t, _KeyBox box, (double, double) range, double height) {
    final pivot = _pivotNow;
    final at = pivot == null
        ? box.rect.center
        : Offset(
            widget.axis.xOf(pivot.frame), _yOf(pivot.value, range, height));
    return Positioned.fromRect(
      rect: Rect.fromCenter(center: at, width: _pivotGrab, height: _pivotGrab),
      child: LumitTooltip(
        message: l10n.graphPivotTip,
        child: MouseRegion(
          cursor: SystemMouseCursors.move,
          child: GestureDetector(
            key: const ValueKey<String>('graph-box-pivot'),
            behavior: HitTestBehavior.opaque,
            supportedDevices: dragDevices,
            dragStartBehavior: DragStartBehavior.down,
            onSecondaryTapUp: (d) => _showBoxMenu(d.globalPosition),
            onPanStart: (_) {
              _pivotAt = at;
              _escape.begin(() => setState(() => _pivot = pivot));
            },
            onPanUpdate: (d) =>
                _movePivot(box, _pivotAt += d.delta, range, height),
            onPanEnd: (_) => _escape.end(),
            onPanCancel: () => _escape.revert(),
            child: CustomPaint(
                painter:
                    _PivotPainter(pivot == null ? t.textMuted : t.textPrimary)),
          ),
        ),
      ),
    );
  }
}

class _PivotPainter extends CustomPainter {
  final Color colour;
  const _PivotPainter(this.colour);

  @override
  void paint(Canvas canvas, Size size) =>
      paintAnchorMark(canvas, size.center(Offset.zero), colour, reach: 10);

  @override
  bool shouldRepaint(_PivotPainter old) => old.colour != colour;
}
