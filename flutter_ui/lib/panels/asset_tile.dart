part of 'project_panel_frb.dart';

final _images = RegExp(
    r'\.(png|jpe?g|gif|bmp|tiff?|exr|dpx|tga|webp|heic|avif|svg|psd|ai)$',
    caseSensitive: false);
final _sounds = RegExp(r'\.(mp3|wav|flac|aif[fc]?|m4a|ogg|opus|aac|wma|ac3)$',
    caseSensitive: false);
final _movies = RegExp(
    r'\.(mov|mp4|m4v|mkv|avi|webm|mpg|mpeg|mts|m2ts|mxf|flv|wmv|vob|ts|ogv|r3d|glb|gltf|fbx|obj)$',
    caseSensitive: false);
bool _allowed(String path) =>
    _images.hasMatch(path) || _sounds.hasMatch(path) || _movies.hasMatch(path);
_Filter _type(String name, BridgeMediaInfo? info) {
  if (info != null) {
    return info.videoCodec == null
        ? _Filter.audio
        : info.isStill
            ? _Filter.stills
            : _Filter.video;
  }
  return _sounds.hasMatch(name)
      ? _Filter.audio
      : _images.hasMatch(name)
          ? _Filter.stills
          : _Filter.video;
}

double _seconds(BridgeMediaInfo? info) => info == null || info.duration.den == 0
    ? 0
    : info.duration.num / info.duration.den;
String _duration(double n) {
  String two(int v) => v.toString().padLeft(2, '0');
  final s = n.floor();
  return [if (s >= 3600) two(s ~/ 3600), two(s ~/ 60 % 60), two(s % 60)]
      .join(':');
}

class _TileQueue {
  static int running = 0;
  static final tasks = <Object, Future<void> Function()>{};
  static void add(Object key, Future<void> Function() action) {
    tasks[key] = action;
    scheduleMicrotask(_drain);
  }

  static void _drain() {
    while (running < 3 && tasks.isNotEmpty) {
      final work = tasks.remove(tasks.keys.first)!;
      running++;
      work().whenComplete(() {
        running--;
        _drain();
      });
    }
  }
}

Future<ui.Image?> _pixels(BridgeRenderedFrame? f) async {
  if (f == null || f.width == 0 || f.height == 0) return null;
  final result = Completer<ui.Image>();
  ui.decodeImageFromPixels(
      f.rgba, f.width, f.height, ui.PixelFormat.rgba8888, result.complete);
  return result.future;
}

class _AssetTile extends StatefulWidget {
  const _AssetTile(
      {super.key,
      required this.view,
      required this.title,
      required this.icon,
      required this.name,
      required this.type,
      this.path,
      this.footage,
      this.comp,
      this.cells,
      this.tint,
      this.openFolder,
      this.disclosure,
      this.package = false,
      this.filmstrip = false,
      this.poster = 0,
      this.duration = 0,
      this.detail = '',
      this.info,
      this.favourite = false,
      this.onStar,
      this.onPosition,
      this.missing = false,
      this.version = 0,
      this.onFacts});
  final _View view;
  final Widget title;
  final String name, icon, detail;
  final Color? tint;
  final String? path;
  final ProjectCells? cells;
  final FootageReference? footage;
  final CompositionReference? comp;
  final BridgeMediaInfo? info;
  final _Filter type;
  final VoidCallback? openFolder;
  final Widget? disclosure;
  bool get folder => openFolder != null || disclosure != null;
  final bool package, favourite, missing, filmstrip;
  final int poster, version;
  final double duration;
  final VoidCallback? onStar;
  final void Function(int)? onPosition;
  final void Function(BridgeMediaInfo)? onFacts;
  @override
  State<_AssetTile> createState() => _AssetTileState();
}

class _AssetTileState extends State<_AssetTile> {
  ui.Image? poster, strip, live;
  List<ui.Image> film = const [];
  int? filmed;
  final filmKey = Object();
  Future<void> _film() async {
    final version = widget.version;
    if (!mounted ||
        !preview ||
        audio ||
        count < 3 ||
        !widget.filmstrip ||
        filmed == version) {
      return;
    }
    final next = <ui.Image>[];
    try {
      for (final part in [.1, .5, .9]) {
        final image = await picture((part * (count - 1)).round());
        if (image != null) next.add(image);
        if (!mounted || image == null) break;
      }
    } catch (_) {}
    if (!mounted || next.length < 3) {
      for (final image in next) {
        image.dispose();
      }
      return;
    }
    final old = film;
    setState(() {
      film = next;
      filmed = version;
    });
    for (final image in old) {
      image.dispose();
    }
  }

  BridgeMediaInfo? facts;
  int? frame;
  double? location;
  int count = 1;
  bool hover = false, reading = false, offline = false;
  bool get missing => widget.missing || offline;
  Timer? timer;
  bool get audio =>
      widget.type == _Filter.audio ||
      facts != null && facts!.videoCodec == null;
  bool get preview => widget.view != _View.list && !widget.missing;
  @override
  void initState() {
    super.initState();
    if (!widget.folder) _TileQueue.add(this, load);
  }

  @override
  void didUpdateWidget(_AssetTile old) {
    super.didUpdateWidget(old);
    if (old.version != widget.version && !widget.folder) {
      _TileQueue.add(this, load);
    }
  }

  void _show(ui.Image? image) {
    if (image == null) return;
    poster?.dispose();
    poster = image;
  }

  @override
  void dispose() {
    timer?.cancel();
    _TileQueue.tasks.remove(this);
    _TileQueue.tasks.remove(filmKey);
    for (final image in film) {
      image.dispose();
    }
    poster?.dispose();
    strip?.dispose();
    live?.dispose();
    super.dispose();
  }

  Future<ui.Image?> picture(int at) async {
    if (widget.comp case final comp?) {
      return Workspace.compStill(comp, at, maxEdge: 448);
    }
    if (widget.footage case final f?) {
      return _pixels(await f.thumbnail(maxEdge: 448, frame: at));
    }
    if (widget.path case final path?) {
      return _pixels(
          await libraryThumbnail(path: path, maxEdge: 448, frame: at));
    }
    return null;
  }

  Future<void> load() async {
    if (!mounted || widget.missing) return;
    try {
      if (widget.footage == null &&
          widget.path != null &&
          !await File(widget.path!).exists()) {
        if (mounted) setState(() => offline = true);
        return;
      }
      if (!mounted || widget.view == _View.list && widget.package) return;
      if (widget.package) {
        if (preview) {
          _show(
              await decodeAssetTile(await templatePoster(path: widget.path!)));
        }
        count = 24;
      } else if (widget.comp case final comp?) {
        count = comp.durationFrames().toInt();
        if (preview) _show(await picture(widget.poster));
      } else if (widget.path != null || widget.footage != null) {
        facts = widget.info ??
            await (widget.footage?.mediaInfo() ??
                libraryMediaInfo(path: widget.path!));
        if (!mounted) return;
        if (facts case final f?) {
          widget.onFacts?.call(f);
          if (!f.isStill && f.fpsDen > 0) {
            count = (_seconds(f) * f.fpsNum / f.fpsDen).round();
          }
        }
        if (audio) {
          count = (_seconds(facts) * 30).ceil().clamp(1, 1 << 40);
        } else if (preview) {
          _show(await _cached());
        }
      }
    } catch (_) {}
    if (!mounted) {
      poster?.dispose();
      poster = null;
      return;
    }
    if (widget.filmstrip && !widget.package) _TileQueue.add(filmKey, _film);
    setState(() {});
  }

  Future<ui.Image?> _cached() async {
    final path = widget.path;
    if (path == null || widget.footage != null) return picture(widget.poster);
    final stat = await File(path).stat();
    if (stat.type != FileSystemEntityType.file) return null;
    final hash = sha256
        .convert(utf8.encode([
          path,
          stat.size,
          stat.modified.millisecondsSinceEpoch,
          widget.poster
        ].join('|')))
        .toString();
    final root = assetPosterFolder().path;
    final file = File(assetJoin(root, '${hash.substring(0, 3)}.tile'));
    try {
      final bytes = await file.readAsBytes();
      if (bytes.length > hash.length &&
          ascii.decode(Uint8List.sublistView(bytes, 0, hash.length)) == hash) {
        final image =
            await decodeAssetTile(Uint8List.sublistView(bytes, hash.length));
        if (image != null) return image;
      }
    } catch (_) {}
    if (!mounted) return null;
    final image = await picture(widget.poster);
    if (image != null) {
      try {
        final data = await image.toByteData(format: ui.ImageByteFormat.png);
        if (data != null) {
          await file.parent.create(recursive: true);
          final temp = File('${file.path}.${MediaLibrary.newId()}.tmp');
          try {
            await temp.writeAsBytes((BytesBuilder(copy: false)
                  ..add(ascii.encode(hash))
                  ..add(data.buffer.asUint8List()))
                .takeBytes());
            await temp.rename(file.path);
          } finally {
            if (await temp.exists()) await temp.delete();
          }
        }
      } catch (_) {}
    }
    return image;
  }

  void seek(double? position) {
    final f =
        position == null || count < 2 ? null : (position * (count - 1)).round();
    if (!audio && position != null && f != null) {
      widget.onPosition?.call(f);
    }
    if (f == frame && (position == null) == (location == null)) return;
    setState(() {
      location = position;
      frame = f;
    });
    if (f == null) {
      live?.dispose();
      live = null;
      return;
    }
    if (!audio && !reading) _TileQueue.add(this, scrub);
  }

  Future<void> scrub() async {
    if (!mounted || frame == null || reading) return;
    reading = true;
    final requested = frame!;
    try {
      if (widget.package) {
        if (strip == null) {
          final img =
              await decodeAssetTile(await templatePreview(path: widget.path!));
          if (!mounted) {
            img?.dispose();
            return;
          }
          setState(() => strip = img);
        }
      } else {
        final img = await picture(requested);
        if (!mounted || frame == null) {
          img?.dispose();
          return;
        }
        live?.dispose();
        setState(() => live = img);
      }
    } catch (_) {
    } finally {
      reading = false;
      if (mounted && !widget.package && frame != null && frame != requested) {
        _TileQueue.add(this, scrub);
      }
    }
  }

  Widget _image(LumitTheme t, double seconds) {
    final showStrip = frame != null && strip != null;
    final img = showStrip ? strip : live ?? poster;
    final image = LayoutBuilder(
        builder: (context, box) => MouseRegion(
            onEnter: (_) {
              if (widget.package && loops(context)) {
                timer?.cancel();
                timer = Timer.periodic(const Duration(milliseconds: 90),
                    (t) => seek((t.tick % 24) / 23));
              }
            },
            onHover: (e) {
              timer?.cancel();
              if (box.maxWidth > 0) {
                seek((e.localPosition.dx / box.maxWidth).clamp(0, 1));
              }
            },
            onExit: (_) {
              timer?.cancel();
              seek(null);
            },
            child: ClipRRect(
                borderRadius: BorderRadius.circular(t.tokens.rSm),
                child: Container(
                    color: t.surface0,
                    child: Stack(fit: StackFit.expand, children: [
                      if (widget.filmstrip && film.length == 3 && frame == null)
                        Row(
                            crossAxisAlignment: CrossAxisAlignment.stretch,
                            children: [
                              for (final still in film)
                                Expanded(
                                    child: RawImage(
                                        image: still, fit: BoxFit.cover))
                            ])
                      else if (img != null)
                        CustomPaint(
                            painter: AssetFramePainter(
                                picture: img,
                                frame: showStrip ? frame : null,
                                frames: 24))
                      else if (audio &&
                          widget.path != null &&
                          seconds > 0 &&
                          !missing)
                        Padding(
                            padding: const EdgeInsets.symmetric(vertical: 3),
                            child: MediaWaveform(
                                path: widget.path!, seconds: seconds))
                      else
                        Center(
                            child: glyph.LumitIcon(
                                missing ? LumitIcons.missing : widget.icon,
                                size: math.min(box.maxHeight * .52, 28),
                                colour: missing ? t.warning : t.textMuted)),
                      if (location != null && (count > 1 || audio))
                        Positioned(
                            left: (box.maxWidth - 1) * location!,
                            top: 0,
                            bottom: 0,
                            width: 1,
                            child: ColoredBox(color: t.textPrimary)),
                    ])))));
    return _skim(image, seconds);
  }

  Widget _skim(Widget child, double seconds) {
    final path = widget.path;
    if (!audio || missing || path == null || path.isEmpty || seconds <= 0) {
      return child;
    }
    return _AudioSkim(path: path, seconds: seconds, child: child);
  }

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    final info = facts ?? widget.info;
    final cells = info != null ? _mediaCells(info) : widget.cells;
    final seconds = widget.duration > 0
        ? widget.duration
        : info?.isStill == true
            ? 0.0
            : _seconds(info);
    final grid = widget.view == _View.grid && !widget.folder;
    final details = widget.view == _View.details && !widget.folder;
    final tint = widget.tint ??
        (widget.type == _Filter.audio
            ? t.labelColour(6)
            : widget.type == _Filter.video || widget.type == _Filter.stills
                ? t.labelColour(1)
                : t.textMuted);
    final missingIcon = missing && !grid && !details;
    final icon = glyph.LumitIcon(missingIcon ? LumitIcons.missing : widget.icon,
        size: projectRowIconSize,
        colour: missingIcon
            ? t.warning
            : missing
                ? t.textMuted
                : tint);
    final meta = projectMetaStyle(t);
    final duration = seconds > 0 ? _duration(seconds) : cells?.duration;
    final mark = widget.onStar != null && (hover || widget.favourite)
        ? LumitTooltip(
            message: widget.favourite ? l10n.assetsUnstar : l10n.assetsStar,
            child: HouseButton(
                small: true,
                frameless: true,
                padding: EdgeInsets.zero,
                onPressed: widget.onStar,
                child: glyph.LumitIcon(
                    widget.favourite ? LumitIcons.starOn : LumitIcons.star,
                    size: projectRowIconSize,
                    colour: widget.favourite ? t.textPrimary : t.textMuted)))
        : null;
    Widget title() => Expanded(child: widget.title);
    final factsLine = [
      if (missing)
        l10n.projectItemMissing
      else if (widget.detail.isNotEmpty)
        widget.detail
      else ...[
        if (cells?.size case final size?) size,
        if (cells?.fps case final fps?) '$fps ${l10n.unitFps}',
        if (info?.videoCodec == null &&
            info?.audioCodec != null &&
            info!.channels > 0)
          projectChannelText(info.channels),
      ]
    ];
    Widget typeMark({bool trailingStar = false}) => SizedBox(
        width: 16,
        height: 18,
        child: !trailingStar && mark != null ? mark : Center(child: icon));
    final row = MouseRegion(
        onEnter: (_) => setState(() => hover = true),
        onExit: (_) => setState(() => hover = false),
        child: LayoutBuilder(builder: (context, box) {
          final width = box.maxWidth;
          if (widget.folder) {
            final count = int.tryParse(widget.detail);
            final ink = widget.tint ?? t.labelColour(0);
            final arrow = widget.disclosure ??
                GestureDetector(
                    onTap: widget.openFolder,
                    behavior: HitTestBehavior.opaque,
                    child: MouseRegion(
                        cursor: SystemMouseCursors.click,
                        child: SizedBox(
                            width: 14,
                            height: projectRowHeight,
                            child: Center(
                                child: Caret(
                                    colour: t.textMuted,
                                    direction: Directionality.of(context) ==
                                            TextDirection.ltr
                                        ? AxisDirection.right
                                        : AxisDirection.left)))));
            return Padding(
                padding: const EdgeInsets.symmetric(horizontal: 4),
                child: Row(children: [
                  arrow,
                  const SizedBox(width: 4),
                  glyph.LumitIcon(LumitIcons.folder,
                      size: box.maxHeight < 28 ? 15 : 19, colour: ink),
                  const SizedBox(width: 6),
                  Flexible(child: widget.title),
                  if (count != null &&
                      width >= 137 + 6 * (widget.detail.length - 1)) ...[
                    const SizedBox(width: 7),
                    LumitTooltip(
                        message: l10n.projectItemCount(count),
                        child: HouseBadge(label: '$count', dot: false)),
                  ],
                  if (widget.onStar != null) ...[
                    const SizedBox(width: 4),
                    SizedBox(width: 16, child: mark)
                  ]
                ]));
          }
          if (grid) {
            final showTime = !missing &&
                duration != null &&
                width >= (duration.length > 5 ? 209 : 164);
            return Padding(
                padding: const EdgeInsetsDirectional.fromSTEB(4, 4, 4, 3),
                child: Column(children: [
                  Expanded(child: _image(t, seconds)),
                  SizedBox(
                      height: 25,
                      child: Row(children: [
                        typeMark(),
                        const SizedBox(width: 4),
                        title(),
                        if (showTime) ...[
                          const SizedBox(width: 6),
                          Text(duration, style: meta)
                        ]
                      ])),
                ]));
          }
          final thumb = math.min((box.maxHeight - 8) * 16 / 9, width * .36);
          final secondLine =
              details && box.maxHeight >= t.density.secondaryRow + 21;
          final separate = !missing && width >= (secondLine ? 390 : 300);
          final time = separate ? cells?.duration ?? duration : duration;
          final parts = [
            if (!separate && time != null && !missing) time,
            ...factsLine,
          ];
          final summary = secondLine && parts.isNotEmpty;
          final trailingStar = widget.onStar != null && width >= 292;
          return Padding(
              padding: EdgeInsetsDirectional.only(
                  start: details ? 4 : projectRowPadding,
                  end: projectRowPadding),
              child: Row(children: [
                if (details) ...[
                  SizedBox(
                      width: thumb,
                      height: thumb * .5625,
                      child: _image(t, seconds)),
                  const SizedBox(width: projectRowGap),
                ],
                if (!summary) ...[
                  typeMark(trailingStar: trailingStar),
                  const SizedBox(width: 5)
                ],
                if (summary)
                  Expanded(
                      child: Column(
                          mainAxisAlignment: MainAxisAlignment.center,
                          crossAxisAlignment: CrossAxisAlignment.stretch,
                          children: [
                        SizedBox(
                            height: t.density.secondaryRow,
                            child: Align(
                                alignment: AlignmentDirectional.centerStart,
                                child: widget.title)),
                        Row(children: [
                          typeMark(trailingStar: trailingStar),
                          const SizedBox(width: 5),
                          Expanded(
                              child: projectFacts(
                                  parts.join(' · '),
                                  missing
                                      ? meta.copyWith(color: t.warning)
                                      : meta)),
                        ])
                      ]))
                else
                  title(),
                if (separate && time != null) ...[
                  const SizedBox(width: projectRowGap),
                  Text(time, style: meta)
                ],
                if (trailingStar) ...[
                  const SizedBox(width: 4),
                  SizedBox(width: 16, child: mark),
                ],
              ]));
        }));
    return Semantics(
        label: [
          if (missing && !details) l10n.projectItemMissing,
          if (widget.favourite) l10n.assetsFavourites,
        ].join(', '),
        child: widget.view == _View.list ? _skim(row, seconds) : row);
  }
}

class _AudioSkim extends StatefulWidget {
  final String path;
  final double seconds;
  final Widget child;
  const _AudioSkim(
      {super.key,
      required this.path,
      required this.seconds,
      required this.child});
  @override
  State<_AudioSkim> createState() => _AudioSkimState();
}

class _AudioSkimState extends State<_AudioSkim> {
  int? _grain;
  void _stop([String? path]) {
    if (_grain == null) return;
    _grain = null;
    scrubSource(path: path ?? widget.path);
  }

  @override
  void didUpdateWidget(_AudioSkim old) {
    super.didUpdateWidget(old);
    if (old.path != widget.path) _stop(old.path);
  }

  @override
  void dispose() {
    _stop();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) => MouseRegion(
      onHover: (e) {
        final owner = context.read<LumitUiState>();
        final width = context.size?.width ?? 0;
        if (width <= 0 || owner.playing.value || owner.sourcePlaying.value) {
          _stop();
          return;
        }
        final count = (widget.seconds * 30).ceil();
        final frame =
            (count * e.localPosition.dx / width).floor().clamp(0, count - 1);
        if (frame == _grain) return;
        _grain = frame;
        scrubSource(path: widget.path, frame: frame);
      },
      onExit: (_) => _stop(),
      child: Listener(
          behavior: HitTestBehavior.translucent,
          onPointerDown: (_) => _stop(),
          child: widget.child));
}
