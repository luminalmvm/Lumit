part of 'timeline_captions_row_frb.dart';

class _Grouping {
  final CaptionTrack track;
  final int at;
  final List<({int count, double frame})> stops = [];
  late int count;
  late final int total;
  late final double origin;
  late double frame;

  _Grouping(this.track, this.at) {
    final left = track.cues[at];
    final words = [...left.words, ...track.cues[at + 1].words];
    count = left.words.length;
    total = words.length;
    for (var k = 0; k <= total; k++) {
      final time = k == total ? words.last.end : words[k].start;
      if (time == null) continue;
      final edge = time.num / time.den * track.fps;
      if (k == count) origin = frame = edge;
      stops.add((count: k, frame: edge));
    }
  }

  bool get changed => count != track.cues[at].words.length;
  bool get merged => count == 0 || count == total;
  double get handle => changed ? (frame - 1e-7).ceilToDouble() : track.starts[at + 1];

  void place(double delta) {
    final target = origin + delta;
    for (final stop in stops) {
      if ((stop.frame - target).abs() < (frame - target).abs()) {
        count = stop.count;
        frame = stop.frame;
      }
    }
  }

  (double, double)? span(int i) {
    if (!changed || (i != at && i != at + 1)) return null;
    final start = track.starts[at], end = track.ends[at + 1];
    if (merged) return i == at ? (start, end) : (end, end);
    return i == at ? (start, handle) : (handle, end);
  }

  String? preview(int i) {
    if (!changed || (i != at && i != at + 1)) return null;
    final pair = track.cues[at].words.followedBy(track.cues[at + 1].words);
    return (merged ? pair : i == at ? pair.take(count) : pair.skip(count)).map((w) => w.text).join(' ');
  }

  int owner(CaptionSegment segment) {
    if (segment.at != at && segment.at != at + 1) return segment.at;
    final i = segment.word! + (segment.at == at ? 0 : track.cues[at].words.length);
    return merged || i < count ? at : at + 1;
  }
}

extension _SpeechPainter on _BlocksPainter {
  ({double start, double end, double shift}) _placement(int at) {
    final start = track.starts[at], end = track.ends[at];
    final id = track.cues[at].clip;
    final owner = id == null || motion == null ? null : clip(id);
    if (owner == null) return (start: start, end: end, shift: 0.0);
    final (a, b) = motion!.span(owner);
    final left = (a - owner.startFrame).toDouble();
    final right = (b - owner.endFrame).toDouble();
    return (start: start + left, end: end + right,
        shift: (left - right).abs() < 1e-6 ? left : 0.0);
  }

  bool _joined(int i) {
    if (!track.sharedEdge(i)) return false;
    final a = track.speech[i].at, b = track.speech[i + 1].at;
    return a == b || _placement(a).shift == _placement(b).shift;
  }

  void _paintSpeech(Canvas canvas, Size size, double seam, double from, double to) {
    final m = look.m;
    final chosen = picked();
    final y = seam + 2;
    final bottom = size.height - 2;
    final held = drag;
    final ink = Paint();
    final radius = Radius.circular(math.min(4, m.timeline.barRadius));
    final placements = <int, ({double start, double end, double shift})>{};
    final offset = motion?.dragShift() ?? 0;
    for (final pass in offset == 0 ? const [0] : [0, offset]) {
      var reach = double.negativeInfinity;
      final stop = track.speechBefore(to + 1 - pass);
      for (var i = math.max(0, track.speechBefore(from - pass) - 1); i < stop; i++) {
        final word = track.speech[i];
        final placement = placements.putIfAbsent(word.at, () => _placement(word.at));
        final shift = placement.shift;
        if (offset != 0 && (shift == offset) != (pass != 0)) continue;
        final active = held != null && held.at == word.at && held.word == word.word;
        final following = held?.next == word;
        final left = axis.xOf(active ? held.start : following ? held!.end : word.start + shift);
        final right = axis.xOf(active ? held.end : word.end + shift);
        if (right <= reach && !active && !following) continue;
        final owner = group?.owner(word) ?? word.at;
        final selected = chosen.contains(track.cues[owner].index);
        final changing = owner != word.at;
        final moving = held != null && held.at == owner && held.word == null;
        final preview = group?.span(owner);
        final a = axis.xOf(moving ? held.start : preview?.$1 ?? placement.start);
        final b = axis.xOf(moving ? held.end : preview?.$2 ?? placement.end);
        final box = Rect.fromLTRB(left, y, math.max(left + 1, right - 1), bottom);
        final shape = RRect.fromRectAndRadius(box, radius);
        reach = box.right;
        ink.color = changing || active || following ? m.accentLine.withValues(alpha: .36)
            : selected ? m.barColour(label, selected: true) : m.inkAt(.12);
        canvas.drawRRect(shape, ink);
        if (box.width > 12 || a > left || b < right) {
          canvas.save();
          canvas.clipRRect(shape);
          if (box.width > 12 && box.height > 8) {
            final inset = editable && box.width >= 32 ? 9.0 : 3.0;
            final title = words(track.wordAt(i).text, m.t.textPrimary, box.width - inset * 2);
            paintUpright(canvas, axis, title,
                Offset(left + inset, box.center.dy - title.height / 2));
          }
          ink.color = m.timeline.ground.withValues(alpha: .62);
          if (!changing && a > left) canvas.drawRect(Rect.fromLTRB(left, y, math.min(a, right), bottom), ink);
          if (!changing && b < right) canvas.drawRect(Rect.fromLTRB(math.max(b, left), y, right, bottom), ink);
          canvas.restore();
        }
        if (track.wordAt(i).needsReview && box.height >= 4) {
          ink.color = m.t.warning;
          canvas.drawRRect(RRect.fromRectAndRadius(
              Rect.fromLTRB(box.left, box.bottom - 3, box.right, box.bottom - 1),
              const Radius.circular(1)), ink);
        }
        if (!editable || box.height < 8) continue;
        final hover = hoverWord == i && joint == null && held == null;
        final middle = box.center.dy;
        if (box.width >= 27 && (hover || active || following || held == null)) {
          ink.color = hover || active || following ? m.t.textPrimary : m.inkAt(.40);
          if (hover || active || following || !_joined(i - 1)) {
            _grip(canvas, ink, left + 5, middle, 8);
          }
          if (hover || active || following || !_joined(i)) {
            _grip(canvas, ink, right - 5, middle, 8);
          }
        }
        if (following || (held == null && _joined(i - 1))) {
          final hot = following || joint == i - 1;
          if (hot || (box.width >= 13 && left - axis.xOf(track.speech[i - 1].start + shift) >= 13)) {
            ink.color = hot ? m.accentLine : m.t.textSecondary;
            _grip(canvas, ink, left - 2, middle, 12);
            _grip(canvas, ink, left + 1, middle, 12);
          }
        }
      }
    }
  }

  void _grip(Canvas canvas, Paint ink, double x, double y, double height) {
    canvas.drawRRect(RRect.fromRectAndRadius(
        Rect.fromCenter(center: Offset(x, y), width: 2, height: height),
        const Radius.circular(1)), ink);
  }

  void _paintGroups(Canvas canvas, double from, double to) {
    final margin = axis.framesOfPx(7);
    final offset = motion?.dragShift() ?? 0;
    for (final pass in offset == 0 ? const [0] : [0, offset]) {
      final until = track.boundaryBefore(to + margin - pass);
      var last = double.negativeInfinity;
      for (var i = track.boundaryBefore(from - margin - pass); i < until; i++) {
        final mark = track.boundaries[i];
        if (group?.at == mark.at) continue;
        final shift = _placement(mark.at + 1).shift;
        if (offset != 0 && (shift == offset) != (pass != 0)) continue;
        if (_placement(mark.at).shift != shift) continue;
        final x = axis.xOf(mark.frame + shift);
        if (x - last < 10 && over != mark.at) continue;
        _handle(canvas, x, over == mark.at);
        last = x;
      }
    }
    final moving = group;
    if (moving != null) _handle(canvas, axis.xOf(moving.handle), true);
  }

  void _handle(Canvas canvas, double x, bool active) {
    final ink = Paint()..color = active ? look.m.accentLine : look.m.t.textSecondary;
    canvas.drawRRect(RRect.fromRectAndRadius(
        Rect.fromLTWH(x - 5, 1, 10, 3), const Radius.circular(1.5)), ink);
    _grip(canvas, ink, x, 6, 8);
  }
}
