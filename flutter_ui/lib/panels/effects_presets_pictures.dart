part of 'effects_presets_panel_frb.dart';

String _pictureOf(BridgePresetInfo preset) =>
    preset.path.replaceFirst(RegExp(r'\.lumfx$'), '.jpg');

mixin _PresetPictures on State<EffectsPresetsPanelFrb> {
  Set<String> _pictured = const {};

  final Map<String, ui.Image?> _pictures = {};

  void _readPictures(List<BridgePresetInfo> presets) {
    _pictured = {
      for (final p in presets)
        if (File(_pictureOf(p)).existsSync()) p.path,
    };
    _pictures.removeWhere((path, picture) {
      if (_pictured.contains(path)) return false;
      picture?.dispose();
      return true;
    });
  }

  void _disposePictures() {
    for (final picture in _pictures.values) {
      picture?.dispose();
    }
  }

  void _askPicture(BridgePresetInfo preset) {
    if (_pictures.containsKey(preset.path)) return;
    _pictures[preset.path] = null;
    () async {
      ui.Image? picture;
      try {
        picture =
            await _decodeTile(await File(_pictureOf(preset)).readAsBytes());
      } catch (_) {}
      if (!mounted || !_pictures.containsKey(preset.path)) {
        picture?.dispose();
        return;
      }
      setState(() => _pictures[preset.path] = picture);
    }();
  }

  Widget _presetGrid(
    List<BridgePresetInfo> presets, {
    required double indent,
    required Widget Function(BridgePresetInfo preset, double width) tile,
  }) {
    return Padding(
      padding: EdgeInsetsDirectional.fromSTEB(_starColumn + indent, 4, 10, 6),
      child: LayoutBuilder(builder: (context, box) {
        final across = math.max(
            2, ((box.maxWidth + _tileGap) / (_tileWidth + _tileGap)).floor());
        final width =
            math.max(1.0, (box.maxWidth - _tileGap * (across - 1)) / across);
        return Wrap(
          spacing: _tileGap,
          runSpacing: _tileGap,
          children: [for (final p in presets) tile(p, width)],
        );
      }),
    );
  }
}

class _PresetTile extends StatefulWidget {
  final BridgePresetInfo preset;
  final double width;
  final ui.Image? picture;
  final bool favourite;
  final VoidCallback onShown;
  final VoidCallback onApply;
  final void Function(Offset at) onMenu;
  final VoidCallback onToggleFavourite;

  const _PresetTile({
    super.key,
    required this.preset,
    required this.width,
    required this.picture,
    required this.favourite,
    required this.onShown,
    required this.onApply,
    required this.onMenu,
    required this.onToggleFavourite,
  });

  @override
  State<_PresetTile> createState() => _PresetTileState();
}

class _PresetTileState extends State<_PresetTile> {
  bool _over = false;

  @override
  void initState() {
    super.initState();
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (mounted) widget.onShown();
    });
  }

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    final preset = widget.preset;
    final cell = MouseRegion(
      onEnter: (_) => setState(() => _over = true),
      onExit: (_) => setState(() => _over = false),
      child: SizedBox(
        width: widget.width,
        height: widget.width * 9 / 16,
        child: Stack(
          children: [
            Positioned.fill(
              child: Container(
                decoration: BoxDecoration(
                  color: t.surface0,
                  borderRadius: BorderRadius.circular(t.tokens.rSm),
                  border:
                      Border.all(color: _over ? t.hairlineStrong : t.hairline),
                ),
                clipBehavior: Clip.antiAlias,
                child: CustomPaint(
                  painter: _TileFramePainter(
                      picture: widget.picture, frame: null, frames: 1),
                ),
              ),
            ),
            if (widget.favourite || _over)
              PositionedDirectional(
                top: 2,
                end: 2,
                child: LumitTooltip(
                  message: widget.favourite
                      ? l10n.tipUnfavourite
                      : l10n.tipFavourite,
                  child: HoverMark(
                    builder: (context, lit) => GestureDetector(
                      key: ValueKey<String>('preset-star-${preset.name}'),
                      behavior: HitTestBehavior.opaque,
                      onTap: widget.onToggleFavourite,
                      child: Padding(
                        padding: const EdgeInsets.all(3),
                        child: lumitIcon(
                          LumitIcon.star,
                          size: iconSize,
                          color: widget.favourite
                              ? t.accent
                              : Color.lerp(t.textMuted, t.textPrimary, lit)!,
                        ),
                      ),
                    ),
                  ),
                ),
              ),
          ],
        ),
      ),
    );
    return Draggable<EffectDragData>(
      data: EffectDragData.preset(preset.path, preset.name),
      dragAnchorStrategy: pointerDragAnchorStrategy,
      feedback: FloatSurface(
        child: Padding(
          padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 4),
          child: Text(preset.name, style: t.small),
        ),
      ),
      child: GestureDetector(
        behavior: HitTestBehavior.opaque,
        onDoubleTap: widget.onApply,
        onSecondaryTapDown: (d) => widget.onMenu(d.globalPosition),
        child: SizedBox(
          width: widget.width,
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              cell,
              const SizedBox(height: 3),
              Text(preset.name,
                  maxLines: 1, overflow: TextOverflow.ellipsis, style: t.body),
            ],
          ),
        ),
      ),
    );
  }
}
