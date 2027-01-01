import 'dart:async';
import 'dart:math' as math;

import 'package:flutter/rendering.dart' show RenderStack;
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:provider/provider.dart';

import '../l10n/strings.dart';
import '../shell/export_queue_rows.dart' show exportFailedWord;
import '../src/rust/api/composition.dart';
import '../src/rust/api/export.dart';
import '../state/comp_time.dart' show regionsOf;
import '../state/export_plan.dart' show exportHalted;
import '../state/export_session.dart';
import '../state/playhead_drag.dart';
import '../state/timecode.dart';
import '../state/ui_state.dart';
import '../theme/theme.dart';
import '../widgets/controls.dart';
import 'export_strip.dart';
import 'mix_waveform.dart';
import 'source_waveform.dart';
import 'timeline_extras_frb.dart';
import 'timeline_source_wave.dart';
import 'waveform_frb.dart';

class ExportTimelinePanel extends StatefulWidget {
  const ExportTimelinePanel({super.key, this.read});

  final ExportStill? read;

  @override
  State<ExportTimelinePanel> createState() => _ExportTimelinePanelState();
}

class _ExportTimelinePanelState extends State<ExportTimelinePanel>
    with TickerProviderStateMixin {
  late final LumitUiState _ui = context.read<LumitUiState>();
  ExportSession get _session => _ui.exportSession;
  late final _strip = widget.read == null
      ? ExportStrip(resting: _resting)
      : ExportStrip(resting: _resting, read: widget.read!);
  late final _mix = MixLanes(this);
  late final _waves = SourceWaveViews(SourceWaveStore.of(_ui), this);
  final _scrub = PlayheadScrub();
  (int, int)? _held;
  (CompositionReference, int?)? _read;
  String _name = '';
  double _aspect = 16 / 9;
  bool _nle = false;

  void _readComp(CompositionReference comp) {
    final read = (comp, _ui.model.revision);
    if (read == _read) return;
    _read = read;
    final settings = comp.getSettings();
    _name = settings.name;
    _aspect = settings.width / math.max(1, settings.height);
    _nle = comp.durationInfo().$1;
  }

  bool _resting() => _ui.playing.value || _session.delivery.active != null;

  void _wake() => unawaited(_strip.fill());

  void _monitored() {
    final comp = _session.running;
    final image = _session.image;
    if (comp != null && image != null) {
      _strip.offer(comp, _session.imageFrame, image);
    }
  }

  @override
  void initState() {
    super.initState();
    _ui.playing.addListener(_wake);
    _session.delivery.addListener(_wake);
    _session.addListener(_monitored);
    _session.watchQueue();
  }

  @override
  void dispose() {
    _ui.playing.removeListener(_wake);
    _session.delivery.removeListener(_wake);
    _session.removeListener(_monitored);
    _session.releaseQueue();
    _scrub.end();
    _strip.dispose();
    _mix.dispose();
    _waves.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final comp = context
        .select<LumitUiState, CompositionReference?>((ui) => ui.selectedComp);
    if (comp == null) return const SizedBox.shrink();
    return ListenableBuilder(
      listenable: Listenable.merge([
        _ui.model,
        _ui.workspace,
        _ui.exportSource,
        _session,
        _session.look,
        _session.rows,
        _session.delivery,
      ]),
      builder: (context, _) =>
          LayoutBuilder(builder: (context, box) => _body(context, comp, box)),
    );
  }

  Widget _body(BuildContext context, CompositionReference comp, BoxConstraints box) {
    final t = ThemeScope.of(context).theme;
    final model = _ui.model;
    final frames = model.durationFrames;
    if (frames <= 0) return const SizedBox.shrink();
    _readComp(comp);
    final fps = model.fps;
    final row = _session.looked;
    final settings = switch (_ui.exportSource.value) {
      final source? when source.comp == comp => source,
      _ => null,
    };
    final waiting = row?.state is BridgeExportQueueState_Waiting;
    final (start, end) = _held ??
        (row != null
            ? _session.rangeOf(row)
            : settings?.range ?? (0, frames));
    final range = (start.clamp(0, frames - 1), end.clamp(1, frames));
    final free = row == null ? settings?.mark != null : waiting;
    final axis = TimelineAxis(
        frames: frames,
        width: box.maxWidth,
        inset: math.max(TimelineAxis.padFor(t), 14));
    final regions = [
      for (final region in regionsOf(comp))
        if (region.$2 < frames) region,
    ];
    final sound = model.layers.any(model.media.hasAudio);
    final room = box.maxHeight - 28 - 20 - 10 - (regions.isEmpty ? 0 : 24);
    final wave = room < 60 ? 0.0 : (room * 0.36).clamp(20.0, 44.0);
    final seconds = frames / fps;
    _mix.show(sound && wave > 0 ? comp : null, model.revision, {null},
        start: 0, end: seconds, pixels: axis.span, duration: seconds);
    return Column(crossAxisAlignment: CrossAxisAlignment.stretch, children: [
      SizedBox(height: 28, child: _head(t, comp, row)),
      Expanded(
        child: ClipRect(
          child: Stack(children: [
            Positioned.fill(
              child: _scrubbing(
                axis,
                Column(
                    crossAxisAlignment: CrossAxisAlignment.stretch,
                    children: [
                      SizedBox(
                        height: 20,
                        child: CustomPaint(
                          painter: TimelineTicksPainter(
                            axis: axis,
                            fps: fps,
                            start: model.startFrame / fps,
                            tick: t.m.lineStrong,
                            label: t.mono
                                .copyWith(fontSize: 10, color: t.textMuted),
                          ),
                        ),
                      ),
                      if (regions.isNotEmpty) const SizedBox(height: 24),
                      Expanded(
                          child: _film(t, comp, axis, range, row, free)),
                      if (wave > 0) ...[
                        const SizedBox(height: 6),
                        SizedBox(
                            height: wave,
                            child: _sound(t, axis, range, sound, fps, row)),
                      ],
                      const SizedBox(height: 10),
                    ]),
              ),
            ),
            for (final (label, from, to) in regions)
              Positioned(
                left: axis.xOf(from),
                width: math.max(
                    12, axis.xOf(to.clamp(0, frames)) - axis.xOf(from) - 1),
                top: 21,
                height: 19,
                child: _Region(
                  label: label,
                  on: range == (from, to.clamp(0, frames)),
                  onPressed: settings?.mark == null || row != null
                      ? null
                      : () {
                          final last = to.clamp(0, frames);
                          final whole = range == (from, last);
                          _ui.exportSource.value?.mark
                              ?.call(whole ? 0 : from, whole ? frames : last);
                          if (!whole) _ui.scrubTo(from);
                        },
                ),
              ),
            PlayheadOverlay(playhead: _ui.playheadFrame, xOf: axis.playheadX),
          ]),
        ),
      ),
    ]);
  }

  Widget _head(LumitTheme t, CompositionReference comp, BridgeExportQueueItem? row) {
    final d = _session.delivery;
    final running = row != null && d.active?.id == row.id;
    final state = switch (row?.state) {
      null => null,
      _ when exportHalted(row!) => l10n.exportStopped,
      BridgeExportQueueState_Waiting() =>
        row.held ? l10n.remotePaused : l10n.exportQueueWaiting,
      BridgeExportQueueState_Running() =>
        row.held ? l10n.remotePaused : l10n.exportingNotice,
      BridgeExportQueueState_Done() => l10n.exportQueueDone,
      BridgeExportQueueState_Failed(:final error) =>
        error == 'cancelled' ? l10n.exportCancelled : exportFailedWord(row),
    };
    final back = _ui.workspace
        .compWorkspace(comp.internalid.toString(), nle: _nle);
    return Padding(
      padding: const EdgeInsets.symmetric(horizontal: 14),
      child: Row(children: [
        Expanded(child: Row(children: [
        Flexible(
          child: Text(
              row == null
                  ? _name
                  : row.path.split(RegExp(r'[/\\]')).last,
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
              style: t.bodyStrong.copyWith(color: t.textPrimary)),
        ),
        if (state != null) ...[
          const SizedBox(width: 10),
          Text(state,
              key: const ValueKey('export-timeline-state'),
              style: t.body.copyWith(color: t.textSecondary)),
          if (running && d.total > 0) ...[
            const SizedBox(width: 6),
            Text('${(d.fraction * 100).floor()}%',
                style: t.mono.copyWith(fontSize: 11, color: t.textSecondary)),
          ],
        ],
        ])),
        const SizedBox(width: 10),
        HouseButton(
          key: const ValueKey('export-timeline-back'),
          small: true,
          onPressed: () => _ui.workspace.openWorkspace(back),
          child: Text(l10n.exportEditIn(back.title),
              maxLines: 1, overflow: TextOverflow.ellipsis),
        ),
      ]),
    );
  }

  Widget _scrubbing(TimelineAxis axis, Widget child) {
    void seek(double x, {bool press = false}) => _scrub.seek(
        _ui, axis.frameAt(x).clamp(0, axis.frames - 1),
        press: press);
    return GestureDetector(
      key: const ValueKey('export-timeline-scrub'),
      behavior: HitTestBehavior.opaque,
      supportedDevices: dragDevices,
      onTapDown: (d) => seek(d.localPosition.dx, press: true),
      onTapUp: (_) => _scrub.end(),
      onHorizontalDragUpdate: (d) => seek(d.localPosition.dx),
      onHorizontalDragEnd: (_) => _scrub.end(),
      onHorizontalDragCancel: _scrub.end,
      child: child,
    );
  }

  Widget _film(LumitTheme t, CompositionReference comp, TimelineAxis axis,
      (int, int) range, BridgeExportQueueItem? row, bool free) {
    return LayoutBuilder(builder: (context, box) {
      final height = box.maxHeight;
      final shape = _aspect;
      final wide = math.max(height * shape, height * 0.9);
      final tiles = wide <= 0 ? 0 : (axis.span / wide).ceil();
      final edge = height * math.max(1, shape) *
          MediaQuery.devicePixelRatioOf(context);
      final at = [
        for (var i = 0; i < tiles; i++)
          axis
              .frameAt(math.min(axis.inset + (i + 0.5) * wide,
                  axis.width - axis.inset - 1))
              .clamp(0, axis.frames - 1),
      ];
      if (tiles > 0) {
        _strip.show(comp, _ui.model.revision, at,
            ((edge / 32).ceil() * 32).clamp(32, 512));
      }
      final done = _done(row, range);
      return Stack(clipBehavior: Clip.none, children: [
        Positioned.fill(
          child: RepaintBoundary(
            child: CustomPaint(
              painter: _FilmPainter(
                strip: _strip,
                frames: at,
                wide: wide,
                axis: axis,
                range: range,
                done: done,
                blank: t.surface2,
                ground: t.m.timeline.ground,
                made: row?.held == true ||
                        row?.state is BridgeExportQueueState_Failed
                    ? t.textMuted
                    : t.m.accentLine,
                radius: t.m.rSm,
              ),
            ),
          ),
        ),
        if (free) ...[
          for (final first in const [true, false])
            _Handle(
              key: ValueKey('export-timeline-${first ? 'start' : 'end'}'),
              axis: axis,
              first: first,
              range: range,
              tint: t.textPrimary,
              clock: _clock,
              onMove: (next) => _move(row, next, first),
              onDone: () => _settle(row),
            ),
        ],
      ]);
    });
  }

  double? _done(BridgeExportQueueItem? row, (int, int) range) {
    final d = _session.delivery;
    if (row == null) return null;
    final (start, end) = range;
    return switch (row.state) {
      BridgeExportQueueState_Running() =>
        start + (end - start) * (d.active?.id == row.id ? d.fraction : 0),
      _ => null,
    };
  }

  String _clock(int frame) {
    final (num, den) = _ui.model.fpsExact;
    return timecodeOfRate(frame + _ui.model.startFrame, num, den);
  }

  void _move(BridgeExportQueueItem? row, (int, int) next, bool first) {
    if (row == null) {
      _ui.exportSource.value?.mark?.call(next.$1, next.$2);
    } else {
      setState(() => _held = next);
    }
    _ui.scrubTo(first ? next.$1 : next.$2 - 1);
  }

  void _settle(BridgeExportQueueItem? row) {
    final held = _held;
    if (row == null || held == null) return;
    _session.trim(row, held.$1, held.$2);
    setState(() => _held = null);
  }

  Widget _sound(LumitTheme t, TimelineAxis axis, (int, int) range, bool sound,
      double fps, BridgeExportQueueItem? row) {
    if (!sound) {
      return Padding(
        padding: EdgeInsets.symmetric(horizontal: axis.inset),
        child: Align(
          alignment: Alignment.centerLeft,
          child: Text(l10n.tipExportNoSound,
              style: t.small.copyWith(color: t.textMuted)),
        ),
      );
    }
    final lane = _mix.lane(null);
    return RepaintBoundary(
      child: CustomPaint(
        foregroundPainter: _DimPainter(
            axis: axis,
            range: range,
            done: _done(row, range),
            ground: t.m.timeline.ground),
        painter: SourceWavePainter(
          views: _waves,
          id: 'export-mix',
          row: 'export-mix',
          scroll: null,
          contentLeft: 0,
          start: axis.xOf(0),
          end: axis.xOf(axis.frames),
          step: axis.perFrame <= 0 ? 0 : 1 / (axis.perFrame * fps),
          colour: t.waveform.rest,
          colours: t.waveform,
          full: t.error,
          style: WaveformStyle.fromSettings(_ui.workspace.interface,
              multiwave: false),
          gainDb: 0,
          columns: lane.columns,
          reveal: lane.reveal,
        ),
      ),
    );
  }
}

void _dim(Canvas canvas, Size size, TimelineAxis axis, (int, int) range,
    double? done, Color ground) {
  void over(num from, num to, double strength) {
    if (to <= from) return;
    canvas.drawRect(
        Rect.fromLTRB(axis.xOf(from), 0, axis.xOf(to), size.height),
        Paint()..color = ground.withValues(alpha: strength));
  }

  over(0, range.$1, 0.78);
  over(range.$2, axis.frames, 0.78);
  if (done != null) over(done, range.$2, 0.58);
}

class _DimPainter extends CustomPainter {
  const _DimPainter(
      {required this.axis,
      required this.range,
      required this.done,
      required this.ground});

  final TimelineAxis axis;
  final (int, int) range;
  final double? done;
  final Color ground;

  @override
  void paint(Canvas canvas, Size size) =>
      _dim(canvas, size, axis, range, done, ground);

  @override
  bool shouldRepaint(_DimPainter old) =>
      old.axis != axis ||
      old.range != range ||
      old.done != done ||
      old.ground != ground;
}

class _FilmPainter extends CustomPainter {
  _FilmPainter(
      {required this.strip,
      required this.frames,
      required this.wide,
      required this.axis,
      required this.range,
      required this.done,
      required this.blank,
      required this.ground,
      required this.made,
      required this.radius})
      : super(repaint: strip);

  final ExportStrip strip;
  final List<int> frames;
  final double wide, radius;
  final TimelineAxis axis;
  final (int, int) range;
  final double? done;
  final Color blank, ground, made;

  @override
  void paint(Canvas canvas, Size size) {
    final left = axis.xOf(0), right = axis.xOf(axis.frames);
    canvas.save();
    canvas.clipRRect(RRect.fromLTRBR(
        left, 0, right, size.height, Radius.circular(radius)));
    canvas.drawPaint(Paint()..color = blank);
    final within = axis.framesOfPx(wide * 2.5);
    final paint = Paint()..filterQuality = FilterQuality.medium;
    for (var i = 0; i < frames.length; i++) {
      final image = strip.near(frames[i],
          frames[i] < (done ?? 0) ? axis.frames.toDouble() : within);
      if (image == null) continue;
      final width = size.height * image.width / image.height;
      canvas.drawImageRect(
          image,
          Offset.zero & Size(image.width.toDouble(), image.height.toDouble()),
          Rect.fromLTWH(left + i * wide + (wide - width) / 2, 0, width,
              size.height),
          paint);
    }
    _dim(canvas, size, axis, range, done, ground);
    if (done case final at?) {
      canvas.drawRect(
          Rect.fromLTRB(axis.xOf(range.$1), size.height - 3, axis.xOf(at),
              size.height),
          Paint()..color = made);
    }
    canvas.restore();
  }

  @override
  bool shouldRepaint(_FilmPainter old) => true;
}

class _Region extends StatelessWidget {
  const _Region({required this.label, required this.on, required this.onPressed});

  final String label;
  final bool on;
  final VoidCallback? onPressed;

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    return Semantics(
      selected: on,
      child: LumitTooltip(
        message: label,
        child: HouseButton(
          small: true,
          frameless: !on,
          active: on,
          padding: const EdgeInsets.symmetric(horizontal: 6),
          onPressed: onPressed,
          child: Align(
            alignment: AlignmentDirectional.centerStart,
            child: Text(label,
                maxLines: 1,
                softWrap: false,
                overflow: TextOverflow.ellipsis,
                style: t.small
                    .copyWith(color: on ? t.textPrimary : t.textSecondary)),
          ),
        ),
      ),
    );
  }
}

class _Handle extends StatefulWidget {
  const _Handle(
      {super.key,
      required this.axis,
      required this.first,
      required this.range,
      required this.tint,
      required this.clock,
      required this.onMove,
      required this.onDone});

  final TimelineAxis axis;
  final bool first;
  final (int, int) range;
  final Color tint;
  final String Function(int frame) clock;
  final void Function((int, int) range) onMove;
  final VoidCallback onDone;

  @override
  State<_Handle> createState() => _HandleState();
}

class _HandleState extends State<_Handle> {
  static const _grab = 22.0;
  static const _bar = 5.0;
  double? _from;
  bool _ringed = false;

  int get _at => widget.first ? widget.range.$1 : widget.range.$2;

  void _to(int frame) {
    final (start, end) = widget.range;
    final next = widget.first
        ? (frame.clamp(0, end - 1), end)
        : (start, frame.clamp(start + 1, widget.axis.frames));
    if (next != widget.range) widget.onMove(next);
  }

  KeyEventResult _key(FocusNode node, KeyEvent event) {
    if (event is KeyUpEvent) {
      widget.onDone();
      return KeyEventResult.ignored;
    }
    final by = HardwareKeyboard.instance.isShiftPressed ? 10 : 1;
    final next = switch (event.logicalKey) {
      LogicalKeyboardKey.arrowLeft || LogicalKeyboardKey.arrowDown => _at - by,
      LogicalKeyboardKey.arrowRight || LogicalKeyboardKey.arrowUp => _at + by,
      LogicalKeyboardKey.home => 0,
      LogicalKeyboardKey.end => widget.axis.frames,
      _ => null,
    };
    if (next == null) return KeyEventResult.ignored;
    _to(next);
    return KeyEventResult.handled;
  }

  void _step(int by) {
    _to(_at + by);
    widget.onDone();
  }

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    final x = widget.axis.xOf(_at);
    final shown = widget.first ? _at : _at - 1;
    final dragging = _from != null;
    return Positioned(
      left: widget.first ? x - (_grab - _bar) / 2 : x - (_grab + _bar) / 2,
      top: -2,
      bottom: -2,
      width: _grab,
      child: Semantics(
        slider: true,
        label: widget.first ? l10n.exportTimelineStart : l10n.exportTimelineEnd,
        value: widget.clock(shown),
        increasedValue: widget.clock(shown + 1),
        decreasedValue: widget.clock(shown - 1),
        onIncrease: () => _step(1),
        onDecrease: () => _step(-1),
        child: Focus(
          onKeyEvent: _key,
          onFocusChange: (on) => setState(() => _ringed = on),
          child: Builder(
            builder: (context) => MouseRegion(
              cursor: SystemMouseCursors.resizeLeftRight,
              child: GestureDetector(
                behavior: HitTestBehavior.opaque,
                supportedDevices: dragDevices,
                onTapDown: (_) => Focus.of(context).requestFocus(),
                onHorizontalDragStart: (d) {
                  Focus.of(context).requestFocus();
                  setState(() => _from =
                      widget.axis.xOf(_at) - _global(d.globalPosition.dx));
                },
                onHorizontalDragUpdate: (d) => _to(widget.axis
                    .frameAt(_from! + _global(d.globalPosition.dx))),
                onHorizontalDragEnd: (_) => _drop(),
                onHorizontalDragCancel: _drop,
                child: Stack(
                    clipBehavior: Clip.none,
                    alignment: Alignment.center,
                    children: [
                      Container(
                        width: _bar,
                        decoration: BoxDecoration(
                          color: widget.tint,
                          borderRadius: BorderRadius.circular(2),
                          border: Border.all(
                              color: t.m.timeline.ground,
                              width: 1,
                              strokeAlign: BorderSide.strokeAlignOutside),
                        ),
                        foregroundDecoration: _ringed && !dragging
                            ? t.m.focusRing(radius: 2)
                            : null,
                      ),
                      if (dragging)
                        Positioned(
                          bottom: null,
                          top: -24,
                          left: widget.first ? 0 : null,
                          right: widget.first ? null : 0,
                          child: DecoratedBox(
                            decoration: BoxDecoration(
                                color: t.m.overlay,
                                borderRadius: BorderRadius.circular(t.m.rSm)),
                            child: Padding(
                              padding: const EdgeInsets.symmetric(
                                  horizontal: 6, vertical: 3),
                              child: Text(widget.clock(shown),
                                  softWrap: false,
                                  style: t.mono.copyWith(
                                      fontSize: 11, color: t.textPrimary)),
                            ),
                          ),
                        ),
                    ]),
              ),
            ),
          ),
        ),
      ),
    );
  }

  double _global(double x) {
    final box = context.findAncestorRenderObjectOfType<RenderStack>();
    return box?.globalToLocal(Offset(x, 0)).dx ?? x;
  }

  void _drop() {
    if (_from == null) return;
    setState(() => _from = null);
    widget.onDone();
  }
}
