part of 'project_panel_frb.dart';

final _images = RegExp(
    r'\.(png|jpe?g|gif|bmp|tiff?|exr|hdr|dpx|tga|targa|p[pgnb]m|webp|heic|avif|svg|eps|psd|ai)$',
    caseSensitive: false);
final _sounds = RegExp(r'\.(mp3|wav|flac|aif[fc]?|m4a|ogg|opus|aac|wma|ac3)$',
    caseSensitive: false);
final _movies = RegExp(
    r'\.(mov|mp4|m4v|mkv|avi|webm|mpg|mpeg|mts|m2ts|mxf|flv|wmv|vob|ts|ogv|r3d|glb|gltf|fbx|obj|lottie)$',
    caseSensitive: false);
bool _allowed(String path) =>
    footageExtensions.contains(_extensionOf(path)) ||
    _images.hasMatch(path) ||
    _sounds.hasMatch(path) ||
    _movies.hasMatch(path);
_Kind _type(String name, BridgeMediaInfo? info) {
  if (info != null) {
    return info.videoCodec == null
        ? _Kind.audio
        : info.isStill
            ? _Kind.stills
            : _Kind.video;
  }
  return _sounds.hasMatch(name)
      ? _Kind.audio
      : _images.hasMatch(name)
          ? _Kind.stills
          : _Kind.video;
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

void queuePicture(Object key, Future<void> Function() action) =>
    _TileQueue.add(key, action);

@visibleForTesting
void forgetUnfinishedAssetPictures() {
  _TileQueue.running = 0;
  _TileQueue.tasks.clear();
}

Future<ui.Image?> _pixels(BridgeRenderedFrame? f) async {
  if (f == null || f.width == 0 || f.height == 0) return null;
  final result = Completer<ui.Image>();
  ui.decodeImageFromPixels(
      f.rgba, f.width, f.height, ui.PixelFormat.rgba8888, result.complete);
  return result.future;
}

/// Where an item's pictures come from.
class _Source {
  final String? path;
  final FootageReference? footage;
  final CompositionReference? comp;
  final bool package;
  final int poster;
  const _Source(
      {this.path,
      this.footage,
      this.comp,
      this.package = false,
      this.poster = 0});

  Future<ui.Image?> frame(int at, {int edge = 448}) async {
    if (comp case final comp?) {
      return Workspace.compStill(comp, at, maxEdge: edge);
    }
    if (footage case final f?) {
      return _pixels(await f.thumbnail(maxEdge: edge, frame: at));
    }
    if (path case final path?) {
      return _pixels(
          await libraryThumbnail(path: path, maxEdge: edge, frame: at));
    }
    return null;
  }

  Future<ui.Image?> still() async {
    final path = this.path;
    if (path != null && footage == null && !mayOpen(path: path)) return null;
    if (package) return decodeAssetTile(await templatePoster(path: path!));
    if (path == null || footage != null) return frame(poster);
    final stat = await File(path).stat();
    if (stat.type != FileSystemEntityType.file) return null;
    final hash = sha256
        .convert(utf8.encode([
          path,
          stat.size,
          stat.modified.millisecondsSinceEpoch,
          poster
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
    final image = await frame(poster);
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
}

typedef _Range = ({double from, double to});

class _AssetTile extends StatefulWidget {
  const _AssetTile(
      {super.key,
      required this.view,
      required this.title,
      required this.icon,
      required this.type,
      required this.source,
      this.cells,
      this.tint,
      this.duration = 0,
      this.longest,
      this.detail = '',
      this.info,
      this.used = const [],
      this.range,
      this.onRange,
      this.selected = false,
      this.playable = false,
      this.favourite = false,
      this.onStar,
      this.onPosition,
      this.missing = false,
      this.version = 0,
      this.twirl,
      this.onFacts});
  final _View view;
  final Widget title;
  final Widget? twirl;
  final String icon, detail;
  final Color? tint;
  final ProjectCells? cells;
  final _Source source;
  final BridgeMediaInfo? info;
  final _Kind type;
  final bool favourite, missing, selected, playable;
  final int version;
  final double duration;

  /// The longest clip shown, which fills the row a filmstrip is measured by.
  final ValueListenable<double>? longest;

  /// The parts compositions show, and the part marked to bring in, in seconds.
  final List<_Range> used;
  final BridgeFootageTrim? range;
  final ValueChanged<BridgeFootageTrim?>? onRange;
  final VoidCallback? onStar;
  final void Function(int)? onPosition;
  final void Function(BridgeMediaInfo)? onFacts;
  @override
  State<_AssetTile> createState() => _AssetTileState();
}

class _AssetTileState extends State<_AssetTile>
    with SingleTickerProviderStateMixin {
  Ticker? _ticker;
  LumitUiState? _owner;
  bool _sound = false, _heard = false, _focused = false;
  bool get _playing => _owner != null;
  double? _pointer;
  int _generation = 0;
  final _scrubKey = Object();
  ui.Image? poster, sheet, live;
  final film = <int, ui.Image?>{};
  final _old = <int>{};
  List<int> _cells = const [];
  final _filmKey = Object();

  BridgeMediaInfo? facts;
  int? frame;
  double? location;
  int count = 1;
  bool hover = false, reading = false, offline = false;
  bool get missing => widget.missing || offline;
  Timer? timer;
  _Source get source => widget.source;
  bool get audio =>
      widget.type == _Kind.audio || facts != null && facts!.videoCodec == null;
  bool get preview => widget.view != _View.list && !widget.missing;

  @override
  void initState() {
    super.initState();
    _TileQueue.add(this, load);
  }

  @override
  void didUpdateWidget(_AssetTile old) {
    super.didUpdateWidget(old);
    if (old.playable && !widget.playable) _stop();
    if (old.version != widget.version) {
      _stop();
      _generation++;
      _old.addAll(film.keys);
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
    _stop(dispose: true);
    _ticker?.dispose();
    timer?.cancel();
    _escape.dispose();
    _TileQueue.tasks.remove(this);
    _TileQueue.tasks.remove(_filmKey);
    _TileQueue.tasks.remove(_scrubKey);
    for (final image in film.values) {
      image?.dispose();
    }
    film.clear();
    poster?.dispose();
    poster = null;
    sheet?.dispose();
    live?.dispose();
    super.dispose();
  }

  Future<void> load() async {
    if (!mounted || widget.missing) return;
    try {
      final path = source.path;
      if (source.footage == null &&
          path != null &&
          (!mayOpen(path: path) || !await File(path).exists())) {
        if (mounted) setState(() => offline = true);
        return;
      }
      if (!mounted || widget.view == _View.list && source.package) return;
      if (source.package) {
        if (preview) _show(await source.still());
        count = 24;
      } else if (source.comp case final comp?) {
        count = comp.durationFrames().toInt();
        if (preview) _show(await source.still());
      } else if (path != null || source.footage != null) {
        facts = widget.info ??
            await (source.footage?.mediaInfo() ??
                libraryMediaInfo(path: path!));
        if (!mounted) return;
        if (facts case final f?) {
          widget.onFacts?.call(f);
          if (!f.isStill) {
            count = LumitUiState.framesOf(LumitUiState.sourceClock(f));
          }
        }
        if (!audio && preview) {
          _show(await source.still());
        }
      }
    } catch (_) {}
    if (!mounted) {
      poster?.dispose();
      poster = null;
      return;
    }
    setState(() {});
    _TileQueue.add(_filmKey, _fill);
  }

  /// Read the strip's frames one at a time, so no clip holds up the others.
  Future<void> _fill() async {
    if (!mounted) return;
    if (source.package) {
      if (widget.view != _View.strips || sheet != null) return;
      ui.Image? image;
      try {
        image =
            await decodeAssetTile(await templatePreview(path: source.path!));
      } catch (_) {}
      if (!mounted) return image?.dispose();
      setState(() => sheet = image);
      return;
    }
    final next = _cells
        .where((at) => !film.containsKey(at) || _old.contains(at))
        .firstOrNull;
    if (next == null) return;
    _old.remove(next);
    ui.Image? image;
    try {
      image = await source.frame(next, edge: 224);
    } catch (_) {}
    if (!mounted) return image?.dispose();
    final before = film[next];
    setState(() => film[next] = image);
    before?.dispose();
    _TileQueue.add(_filmKey, _fill);
  }

  void _toggle() {
    if (_playing) return _stop();
    final info = facts;
    final footage = source.footage;
    if (info == null || footage == null) return;
    final ui = context.read<LumitUiState>();
    ui.stopAudioPreview?.call();
    if (ui.playing.value) ui.stopPlayback();
    if (ui.sourcePlaying.value) ui.sourceStop?.call();
    _sound = _heard = false;
    if (info.audioCodec != null) {
      try {
        _sound = footage.previewAudio(arrival: ui.streamsArrival);
      } catch (_) {}
    }
    if (audio && !_sound) return;
    _owner = ui;
    ui.stopAudioPreview = _stop;
    _generation++;
    seek(null);
    (_ticker ??= createTicker(_tick)).start();
    seek(0);
  }

  void _stop({bool dispose = false}) {
    final ui = _owner;
    if (ui == null) return;
    _owner = null;
    ui.stopAudioPreview = null;
    _ticker?.stop();
    if (_sound) audioStop();
    _generation++;
    if (!dispose) {
      seek(null);
      if (_pointer != null) seek(_pointer);
    }
  }

  void _tick(Duration elapsed) {
    final info = facts;
    if (info == null) return _stop();
    var seconds = elapsed.inMicroseconds / 1e6;
    if (_sound) {
      final clock = audioClock();
      if (!clock.playing) {
        if (_heard || elapsed > const Duration(seconds: 20)) _stop();
        return;
      }
      _heard = true;
      seconds = clock.seconds;
    }
    if (seconds >= _seconds(info)) return _stop();
    final rate = audio ? 30 : info.fpsNum / info.fpsDen;
    final next = (seconds * rate).floor().clamp(0, count - 1);
    if (next != frame) seek(next / math.max(1, count - 1));
  }

  void seek(double? position) {
    final f =
        position == null || count < 2 ? null : (position * (count - 1)).round();
    if (!_playing && !audio && position != null && f != null) {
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
    if (!audio && !reading) _TileQueue.add(_scrubKey, scrub);
  }

  Future<void> scrub() async {
    if (!mounted || frame == null || reading) return;
    reading = true;
    final requested = frame!;
    final generation = _generation;
    try {
      if (source.package) {
        if (sheet == null) {
          final img =
              await decodeAssetTile(await templatePreview(path: source.path!));
          if (!mounted) {
            img?.dispose();
            return;
          }
          setState(() => sheet = img);
        }
      } else {
        final img =
            await source.frame(requested, edge: widget.playable ? 256 : 448);
        if (!mounted || generation != _generation || frame == null) {
          img?.dispose();
          return;
        }
        live?.dispose();
        setState(() => live = img);
      }
    } catch (_) {
    } finally {
      reading = false;
      if (mounted &&
          !source.package &&
          frame != null &&
          (frame != requested || generation != _generation)) {
        _TileQueue.add(_scrubKey, scrub);
      }
    }
  }

  final _escape = DragEscape();
  RegionDrag? _drag;
  FrameRegion? _marking;

  FrameRegion? get _region {
    if (_marking != null) return _marking;
    final trim = widget.range;
    final info = facts;
    if (trim == null || info == null || count < 2) return null;
    final bounds =
        LumitUiState.sourceBounds(LumitUiState.sourceClock(info), trim);
    if (bounds.start == null && bounds.end == null) return null;
    final first = (bounds.start ?? 0).clamp(0, count - 1);
    return (start: first, end: (bounds.end ?? count).clamp(first + 1, count));
  }

  bool _marks(TimelineAxis axis, PointerEvent e) {
    final keys = HardwareKeyboard.instance;
    if (keys.isShiftPressed || keys.isControlPressed || keys.isMetaPressed) {
      return false;
    }
    final now = _region;
    final x = e.localPosition.dx;
    return now == null ||
        e.buttons == kSecondaryButton ||
        RegionDrag.edgeAt(axis, x, now) != null ||
        x < axis.xOf(now.start) ||
        x > axis.xOf(now.end);
  }

  void _mark(TimelineAxis axis, double x) {
    final drag = _drag;
    if (!_escape.running || drag == null) return;
    final frame = axis.frameAt(x + drag.offset).clamp(0, count);
    setState(() => _marking = drag.span(frame, count));
    seek(frame / count);
  }

  Widget _marker(TimelineAxis axis, Widget child) => widget.onRange == null ||
          facts == null ||
          count < 2 ||
          missing
      ? child
      : RawGestureDetector(gestures: {
          _RangeDrag: GestureRecognizerFactoryWithHandlers<_RangeDrag>(
              () => _RangeDrag(),
              (drag) => drag
                ..takes = ((event) => _marks(axis, event))
                ..onStart = (d) {
                  final x = d.localPosition.dx;
                  final now = _region;
                  final edge =
                      drag.secondary ? null : RegionDrag.edgeAt(axis, x, now);
                  _drag = RegionDrag(axis, x, left: edge, region: now);
                  _escape.begin(() => setState(() => _marking = null));
                }
                ..onUpdate = ((d) => _mark(axis, d.localPosition.dx))
                ..onCancel = _escape.revert
                ..onEnd = (_) {
                  final span = _marking;
                  final keep = _escape.end();
                  setState(() => _marking = null);
                  if (!keep || span == null || span.end <= span.start) return;
                  widget.onRange!(LumitUiState.sourceTrim(
                      LumitUiState.sourceClock(facts!), span.start, span.end));
                }),
        }, child: child);

  /// A picture or a strip, with what lies over it.
  Widget _well(LumitTheme t, double seconds, Widget Function(Size) inside) {
    final usage = seconds > 0 && widget.used.isNotEmpty
        ? IgnorePointer(
            child: CustomPaint(
              painter: _PartsPainter(widget.used, seconds, t.textPrimary, t.surface0),
            ),
          )
        : null;
    final picture = LayoutBuilder(builder: (context, box) {
      final width = box.maxWidth;
      final range = _region;
      final axis = TimelineAxis(frames: count, width: width, inset: 0);
      final at = location;
      final time =
          at != null && seconds > 0 && width >= 90 ? at * seconds : null;
      final star = widget.onStar != null && (hover || widget.favourite);
      return MouseRegion(
          onEnter: (_) {
            if (source.package && loops(context)) {
              timer?.cancel();
              timer = Timer.periodic(const Duration(milliseconds: 90),
                  (t) => seek((t.tick % 24) / 23));
            }
          },
          onHover: (e) {
            timer?.cancel();
            if (width <= 0) return;
            _pointer = (e.localPosition.dx / width).clamp(0, 1);
            if (!_playing) seek(_pointer);
          },
          onExit: (_) {
            timer?.cancel();
            _pointer = null;
            if (!_playing) seek(null);
          },
          child: _marker(
              axis,
              ClipRRect(
                  borderRadius: BorderRadius.circular(t.tokens.rSm),
                  child: ColoredBox(
                      color: t.surface0,
                      child: Stack(fit: StackFit.expand, children: [
                        inside(box.biggest),
                        if (usage != null) usage,
                        if (at != null && (count > 1 || audio))
                          Positioned(
                              left: (width - 1) * at,
                              top: 0,
                              bottom: 0,
                              width: 1,
                              child: ColoredBox(color: t.textPrimary)),
                        if (time != null)
                          Positioned(
                              right: 4,
                              bottom: 5,
                              child: _backed(
                                  t,
                                  Text(_duration(time),
                                      textDirection: TextDirection.ltr,
                                      style: projectMetaStyle(t)
                                          .copyWith(color: t.textPrimary)))),
                        if (range != null) ...[
                          RegionShade(axis: axis, region: range),
                          RegionHandles(axis: axis, region: range),
                        ],
                        if (widget.playable &&
                            facts != null &&
                            !missing &&
                            seconds > 0 &&
                            (audio || count > 1 && facts!.fpsDen > 0))
                          Positioned(
                              left: 4,
                              bottom: 4,
                              child: Focus(
                                  canRequestFocus: false,
                                  onFocusChange: (value) {
                                    if (mounted) {
                                      setState(() => _focused = value);
                                    }
                                  },
                                  child: Opacity(
                                      opacity:
                                          hover || _playing || _focused ? 1 : 0,
                                      child: _backed(
                                          t,
                                          _button(
                                              t,
                                              _playing
                                                  ? l10n.projectPreviewStop
                                                  : l10n.sourcePlay,
                                              _playing
                                                  ? LumitIcons.stop
                                                  : LumitIcons.play,
                                              (_) => _toggle(),
                                              key: const ValueKey(
                                                  'project-preview-play')),
                                          pad: 2)))),
                        if (star)
                          PositionedDirectional(
                              top: 4,
                              end: 4,
                              child: _backed(
                                  t,
                                  _starButton(
                                      t, widget.favourite, widget.onStar),
                                  pad: 3)),
                      ])))));
    });
    return _ring(t, widget.selected, _skim(picture, seconds));
  }

  Widget _backed(LumitTheme t, Widget child, {double pad = 0}) => DecoratedBox(
      decoration: BoxDecoration(
          color: t.surface0.withValues(alpha: .72),
          borderRadius: BorderRadius.circular(t.tokens.rSm)),
      child: Padding(
          padding: EdgeInsets.symmetric(
              horizontal: math.max(pad, 4), vertical: math.max(pad, 1)),
          child: child));

  Widget _still(LumitTheme t, double seconds, Size box) {
    final sheeted = frame != null && sheet != null;
    final img = sheeted ? sheet : live ?? poster;
    if (img != null) {
      return CustomPaint(
          painter: AssetFramePainter(
              picture: img, frame: sheeted ? frame : null, frames: 24));
    }
    return _bare(t, seconds, box);
  }

  Widget _bare(LumitTheme t, double seconds, Size box) {
    final path = source.path;
    if (audio && path != null && seconds > 0 && !missing) {
      return Padding(
          padding: const EdgeInsets.symmetric(vertical: 3),
          child: MediaWaveform(path: path, seconds: seconds));
    }
    return Center(
        child: glyph.LumitIcon(missing ? LumitIcons.missing : widget.icon,
            size: math.min(box.height * .52, 28),
            colour: missing ? t.warning : t.textMuted));
  }

  /// Frames are read at one of these places along a clip, so a panel dragged
  /// wider reads only the ones it hasn't got.
  static const int _places = 48;

  Widget _film(LumitTheme t, double seconds, Size box) {
    final info = facts;
    final shape = info != null && info.width > 0 && info.height > 0
        ? (info.width / info.height).clamp(.5, 2.4)
        : 16 / 9;
    final ideal = box.height * shape;
    if (audio || missing || ideal <= 0 || box.width <= 0 || count < 2) {
      return _still(t, seconds, box);
    }
    final cells = math.max(1, (box.width / ideal).round());
    final cell = box.width / cells;
    _cells = [
      for (var i = 0; i < cells; i++)
        (((i + .5) * cell / box.width).clamp(0.0, 1.0) * _places).round() *
            (count - 1) ~/
            _places
    ];
    if (!source.package &&
        _cells.any((at) => !film.containsKey(at) || _old.contains(at))) {
      _TileQueue.add(_filmKey, _fill);
    }
    if (source.package ? sheet == null : film.values.every((i) => i == null)) {
      return _still(t, seconds, box);
    }
    return CustomPaint(
        painter: _FilmPainter(
            film: film,
            cells: _cells,
            cell: cell,
            count: count,
            sheet: source.package ? sheet : null,
            live: live,
            at: location));
  }

  Widget _skim(Widget child, double seconds) {
    final path = source.path;
    if (!audio || missing || path == null || path.isEmpty || seconds <= 0) {
      return child;
    }
    return _AudioSkim(path: path, seconds: seconds, child: child);
  }

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    final info = facts ?? widget.info;
    final still = info?.isStill ?? widget.type == _Kind.stills;
    final seconds = still
        ? 0.0
        : widget.duration > 0
            ? widget.duration
            : _seconds(info);
    final face = switch (widget.view) {
      _View.list => _row(t, info, seconds),
      _View.pictures => _card(t, seconds),
      _View.strips => _strip(t, seconds, still),
    };
    return Semantics(
        label: [
          if (missing) l10n.projectItemMissing,
          if (widget.favourite) l10n.assetsFavourites,
        ].join(', '),
        child: MouseRegion(
            onEnter: (_) => setState(() => hover = true),
            onExit: (_) => setState(() => hover = false),
            child: face));
  }

  Widget _icon(LumitTheme t) =>
      glyph.LumitIcon(missing ? LumitIcons.missing : widget.icon,
          size: projectRowIconSize,
          colour: missing
              ? t.warning
              : widget.tint ??
                  switch (widget.type) {
                    _Kind.audio => t.labelColour(6),
                    _Kind.video || _Kind.stills => t.labelColour(1),
                    _ => t.textMuted,
                  });

  Widget _card(LumitTheme t, double seconds) =>
      Column(crossAxisAlignment: CrossAxisAlignment.stretch, children: [
        Expanded(child: _well(t, seconds, (box) => _still(t, seconds, box))),
        SizedBox(
            height: _captionHeight,
            child: LayoutSelector<bool>(
                select: (box) => seconds > 0 && !missing && box.maxWidth >= 128,
                builder: (context, duration) => Row(children: [
                      _icon(t),
                      const SizedBox(width: 6),
                      Expanded(child: widget.title),
                      if (duration) ...[
                        const SizedBox(width: 6),
                        Text(_duration(seconds),
                            textDirection: TextDirection.ltr,
                            style: projectMetaStyle(t)),
                      ],
                    ]))),
      ]);

  Widget _strip(LumitTheme t, double seconds, bool still) {
    Widget film(double longest) => LayoutBuilder(builder: (context, box) {
          final high = box.maxHeight - _captionHeight;
          final marks = widget.longest == null && seconds > 0 ? _region : null;
          final least = math.min(high * 16 / 9, box.maxWidth);
          final wide = widget.longest == null
              ? box.maxWidth
              : longest <= 0 || seconds <= 0
                  ? least
                  : (box.maxWidth * seconds / longest)
                      .clamp(least, box.maxWidth);
          final image = still ? poster : null;
          return Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                if (image != null)
                  SizedBox(
                      height: high,
                      child: Align(
                          alignment: AlignmentDirectional.centerStart,
                          child: AspectRatio(
                              aspectRatio: image.width / image.height,
                              child: _well(t, seconds,
                                  (box) => _still(t, seconds, box)))))
                else
                  SizedBox(
                      width: wide,
                      height: high,
                      child:
                          _well(t, seconds, (box) => _film(t, seconds, box))),
                SizedBox(
                    height: _captionHeight,
                    child: Row(children: [
                      _icon(t),
                      const SizedBox(width: 6),
                      Flexible(child: widget.title),
                      if (seconds > 0 && !missing) ...[
                        const SizedBox(width: 10),
                        if (marks != null && box.maxWidth >= 318)
                          Text(
                              '${timecodeOfSecondsMs(marks.start * seconds / count)} – ${timecodeOfSecondsMs(marks.end * seconds / count)}',
                              textDirection: TextDirection.ltr,
                              style: projectMetaStyle(t))
                        else
                          Text(_duration(seconds),
                              textDirection: TextDirection.ltr,
                              style: projectMetaStyle(t)),
                        if (marks != null && widget.onRange != null)
                          _button(t, l10n.assetsClearRange, LumitIcons.reset,
                              (_) => widget.onRange!(null),
                              key: const ValueKey('asset-clear-range')),
                      ],
                    ])),
              ]);
        });
    final longest = widget.longest;
    return longest == null
        ? film(seconds)
        : ValueListenableBuilder<double>(
            valueListenable: longest, builder: (_, value, __) => film(value));
  }

  Widget _row(LumitTheme t, BridgeMediaInfo? info, double seconds) {
    final meta = projectMetaStyle(t);
    final cells = info != null ? _mediaCells(info) : widget.cells;
    final fps = cells?.fps;
    Widget cell(double width, String? text) => SizedBox(
        width: width,
        child: Text(text ?? '',
            style: meta, maxLines: 1, overflow: TextOverflow.ellipsis));
    return LayoutSelector<({bool detail, bool size, bool duration})>(
        select: (box) => (
          detail: widget.detail.isNotEmpty && box.maxWidth >= 220,
          size: box.maxWidth >= 380,
          duration: box.maxWidth >= (widget.twirl == null ? 180 : 260),
        ),
        builder: (context, show) => Padding(
            padding: const EdgeInsets.symmetric(horizontal: projectRowPadding),
            child: Row(children: [
              if (widget.twirl case final twirl?) twirl,
              _icon(t),
              const SizedBox(width: projectRowGap),
              Expanded(child: widget.title),
              if (missing)
                Text(l10n.projectItemMissing,
                    style: meta.copyWith(color: t.warning))
              else if (show.detail)
                Text(widget.detail, style: meta)
              else if (show.size) ...[
                const SizedBox(width: projectRowGap),
                cell(74, cells?.size),
                cell(56, fps == null ? null : '$fps ${l10n.unitFps}'),
              ],
              const SizedBox(width: projectRowGap),
              if (show.duration)
                SizedBox(
                    width: 40,
                    child: seconds > 0 && !missing
                        ? Text(_duration(seconds),
                            textAlign: TextAlign.end,
                            textDirection: TextDirection.ltr,
                            maxLines: 1,
                            softWrap: false,
                            overflow: TextOverflow.visible,
                            style: meta)
                        : null),
              SizedBox(
                  width: 24,
                  child: widget.onStar != null && (hover || widget.favourite)
                      ? _starButton(t, widget.favourite, widget.onStar)
                      : null),
            ])));
  }
}

Widget _starButton(LumitTheme t, bool on, VoidCallback? star) => LumitTooltip(
    message: on ? l10n.assetsUnstar : l10n.assetsStar,
    child: HouseButton(
        small: true,
        frameless: true,
        padding: EdgeInsets.zero,
        onPressed: star,
        child: glyph.LumitIcon(on ? LumitIcons.starOn : LumitIcons.star,
            size: projectRowIconSize,
            colour: on ? t.textPrimary : t.textMuted)));

Widget _ring(LumitTheme t, bool on, Widget child) =>
    Stack(fit: StackFit.expand, clipBehavior: Clip.none, children: [
      child,
      if (on)
        Positioned(
            left: -3,
            right: -3,
            top: -3,
            bottom: -3,
            child: IgnorePointer(
                child: DecoratedBox(
                    decoration: BoxDecoration(
                        border: Border.all(color: t.textPrimary, width: 1.5),
                        borderRadius:
                            BorderRadius.circular(t.tokens.rSm + 3))))),
    ]);

class _RangeDrag extends HorizontalDragGestureRecognizer {
  _RangeDrag()
      : super(
            supportedDevices: dragDevices,
            allowedButtonsFilter: (buttons) =>
                buttons == kPrimaryButton || buttons == kSecondaryButton) {
    dragStartBehavior = DragStartBehavior.down;
  }
  bool secondary = false;
  bool Function(PointerEvent)? takes;
  @override
  bool isPointerAllowed(PointerEvent event) {
    secondary = event.buttons == kSecondaryButton;
    return (takes?.call(event) ?? false) && super.isPointerAllowed(event);
  }
}

class _PartsPainter extends CustomPainter {
  _PartsPainter(this.used, this.seconds, this.ink, this.ground);

  final List<_Range> used;
  final double seconds;
  final Color ink, ground;
  late final _lines = Float32List(used.length * 4);

  @override
  void paint(Canvas canvas, Size size) {
    final scale = size.width / seconds;
    var n = 0;
    for (final part in used) {
      if (part.from >= seconds) break;
      _lines[n++] = part.from * scale;
      _lines[n++] = size.height - 2;
      _lines[n++] = math.min(part.to, seconds) * scale;
      _lines[n++] = size.height - 2;
    }
    if (n == 0) return;
    final lines = n == _lines.length ? _lines : Float32List.sublistView(_lines, 0, n);
    final pen = Paint()..strokeWidth = 2;
    canvas
      ..save()
      ..drawRawPoints(ui.PointMode.lines, lines, pen..color = ground.withValues(alpha: .5))
      ..translate(0, 1)
      ..drawRawPoints(ui.PointMode.lines, lines, pen..color = ink.withValues(alpha: .85))
      ..restore();
  }

  @override
  bool shouldRepaint(_PartsPainter old) =>
      old.ink != ink || old.ground != ground || old.seconds != seconds ||
      !listEquals(old.used, used);
}

class _FilmPainter extends CustomPainter {
  final Map<int, ui.Image?> film;
  final List<int> cells;
  final double cell;
  final int count;
  final ui.Image? sheet, live;
  final double? at;
  const _FilmPainter(
      {required this.film,
      required this.cells,
      required this.cell,
      required this.count,
      required this.sheet,
      required this.live,
      required this.at});

  @override
  void paint(Canvas canvas, Size size) {
    final under = at == null
        ? -1
        : (at! * size.width / cell).floor().clamp(0, cells.length - 1);
    for (final (i, frame) in cells.indexed) {
      final box = Rect.fromLTWH(i * cell, 0, cell, size.height);
      if (sheet case final sheet?) {
        final shown = i == under ? at! : frame / math.max(1, count - 1);
        final wide = sheet.width / 24;
        final from = Rect.fromLTWH(
            (shown * 23).round() * wide, 0, wide, sheet.height.toDouble());
        canvas.drawImageRect(
            sheet, from, box, Paint()..filterQuality = FilterQuality.medium);
        continue;
      }
      final image = i == under ? live ?? film[frame] : film[frame];
      if (image == null) continue;
      paintImage(
          canvas: canvas,
          rect: box,
          image: image,
          fit: BoxFit.cover,
          filterQuality: FilterQuality.medium);
    }
  }

  @override
  bool shouldRepaint(_FilmPainter old) => true;
}

/// A folder: the first few pictures inside it, or a short row above the strips.
class _FolderTile extends StatefulWidget {
  final _View view;
  final Widget title;
  final Widget? twirl;
  final int? count;
  final Color? tint;
  final bool connected;
  final bool selected, favourite;
  final VoidCallback? onStar;

  /// The pictures to show, asked for again whenever [stamp] changes.
  final Future<List<_Source>> Function() pictures;
  final Object stamp;
  const _FolderTile(
      {super.key,
      required this.view,
      required this.title,
      required this.pictures,
      required this.stamp,
      this.connected = false,
      this.twirl,
      this.count,
      this.tint,
      this.selected = false,
      this.favourite = false,
      this.onStar});
  @override
  State<_FolderTile> createState() => _FolderTileState();
}

class _FolderTileState extends State<_FolderTile> {
  List<ui.Image> images = const [];
  bool hover = false;

  @override
  void initState() {
    super.initState();
    if (widget.view == _View.pictures) _TileQueue.add(this, _load);
  }

  @override
  void didUpdateWidget(_FolderTile old) {
    super.didUpdateWidget(old);
    if (widget.view == _View.pictures && old.stamp != widget.stamp) {
      _TileQueue.add(this, _load);
    }
  }

  @override
  void dispose() {
    _TileQueue.tasks.remove(this);
    for (final image in images) {
      image.dispose();
    }
    super.dispose();
  }

  Future<void> _load() async {
    final stamp = widget.stamp;
    final next = <ui.Image>[];
    try {
      for (final source in await widget.pictures()) {
        if (!mounted || stamp != widget.stamp) break;
        try {
          if (await source.still() case final image?) next.add(image);
        } catch (_) {}
      }
    } catch (_) {}
    final old = images;
    if (!mounted || stamp != widget.stamp) {
      for (final image in next) {
        image.dispose();
      }
      return;
    }
    setState(() => images = next);
    for (final image in old) {
      image.dispose();
    }
  }

  Widget _name(LumitTheme t) => Row(children: [
        if (widget.twirl case final twirl?) twirl,
        if (widget.view != _View.pictures || images.isNotEmpty) ...[
          glyph.LumitIcon(LumitIcons.folder,
              size: projectRowIconSize, colour: widget.tint ?? t.textMuted),
          const SizedBox(width: 6),
        ],
        Expanded(child: widget.title),
        if (widget.connected) _connectedMark(t),
        if (widget.onStar != null &&
            widget.view != _View.pictures &&
            (hover || widget.favourite)) ...[
          const SizedBox(width: 4),
          _starButton(t, widget.favourite, widget.onStar),
        ],
        if (widget.count case final count?) ...[
          const SizedBox(width: 6),
          Text('$count', style: projectMetaStyle(t)),
        ],
      ]);

  Widget _collage(LumitTheme t) {
    Widget line(Iterable<ui.Image> images) => Expanded(
            child: Row(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                spacing: 3,
                children: [
              for (final image in images)
                Expanded(
                    child: ClipRRect(
                        borderRadius: BorderRadius.circular(t.tokens.rSm / 2),
                        child: RawImage(
                            image: image,
                            fit: BoxFit.cover,
                            filterQuality: FilterQuality.medium)))
            ]));
    if (images.isEmpty) {
      return Center(
          child: glyph.LumitIcon(LumitIcons.folder,
              size: 28, colour: widget.tint ?? t.textMuted));
    }
    return Padding(
        padding: const EdgeInsets.all(5),
        child: Column(spacing: 3, children: [
          line(images.take(2)),
          if (images.length > 2) line(images.skip(2)),
        ]));
  }

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    return MouseRegion(
        onEnter: (_) => setState(() => hover = true),
        onExit: (_) => setState(() => hover = false),
        child: widget.view != _View.pictures
            ? HoverFill(
                selected: widget.selected,
                inset: widget.view == _View.list,
                radius: BorderRadius.circular(t.m.rSm),
                child: SizedBox.expand(
                    child: Padding(
                        padding: EdgeInsets.symmetric(
                            horizontal: widget.view == _View.list
                                ? projectRowPadding
                                : 7),
                        child: _name(t))))
            : Column(crossAxisAlignment: CrossAxisAlignment.stretch, children: [
                Expanded(
                    child: _ring(
                        t,
                        widget.selected,
                        DecoratedBox(
                            decoration: BoxDecoration(
                                color: hover ? t.surface3 : t.surface2,
                                borderRadius:
                                    BorderRadius.circular(t.tokens.rSm)),
                            child: Stack(fit: StackFit.expand, children: [
                              _collage(t),
                              if (widget.onStar != null &&
                                  (hover || widget.favourite))
                                PositionedDirectional(
                                    top: 6,
                                    end: 6,
                                    child: _starButton(
                                        t, widget.favourite, widget.onStar)),
                            ])))),
                SizedBox(height: _captionHeight, child: _name(t)),
              ]));
  }
}

class _AudioSkim extends StatefulWidget {
  final String path;
  final double seconds;
  final Widget child;
  const _AudioSkim(
      {required this.path, required this.seconds, required this.child});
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
        if (width <= 0 ||
            owner.playing.value ||
            owner.sourcePlaying.value ||
            owner.stopAudioPreview != null) {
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
