import 'dart:math' as math;

import '../state/os_keys.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';

import '../l10n/strings.dart';
import '../state/portfolio.dart';
import '../theme/motion.dart';
import '../widgets/controls.dart';
import 'portfolio_page_tiles.dart';

void portfolioFit(TextEditingController field, int most,
    {bool newlines = false, int? lines}) {
  final typed = field.text;
  final caret = field.selection.isValid ? field.selection.end : typed.length;
  final after =
      portfolioText(typed.substring(caret), most, newlines: newlines);
  var before = portfolioText(typed.substring(0, caret), most - after.length,
      newlines: newlines);
  if (lines != null) {
    final room = lines - '\n'.allMatches(after).length;
    before = before.split('\n').take(math.max(1, room)).join('\n');
  }
  if (before + after == typed) return;
  field.value = TextEditingValue(
      text: before + after,
      selection: TextSelection.collapsed(offset: before.length));
}

String portfolioLinkLabel(String link) {
  if (link.startsWith('mailto:')) return l10n.portfolioLinkEmail;
  final host = (Uri.tryParse(link)?.host ?? link).toLowerCase();
  final bare = host.startsWith('www.') ? host.substring(4) : host;
  if (bare.isEmpty) return link;
  return switch (bare) {
    'instagram.com' => 'Instagram',
    'youtube.com' || 'youtu.be' => 'YouTube',
    'vimeo.com' => 'Vimeo',
    'x.com' || 'twitter.com' => 'X',
    'bsky.app' => 'Bluesky',
    'linkedin.com' => 'LinkedIn',
    'behance.net' => 'Behance',
    'artstation.com' => 'ArtStation',
    'dribbble.com' => 'Dribbble',
    'github.com' => 'GitHub',
    'tiktok.com' => 'TikTok',
    'twitch.tv' => 'Twitch',
    'discord.gg' || 'discord.com' => 'Discord',
    _ => bare,
  };
}

class PortfolioInPlace extends StatefulWidget {
  final String id, value, ghost;
  final TextStyle style;
  final Color ghostColour;
  final int max, lines;
  final int? clamp;
  final bool multiline, editable, editing;
  final VoidCallback onStart, onCancel;
  final ValueChanged<String> onKeep;

  const PortfolioInPlace({
    super.key,
    required this.id,
    required this.value,
    required this.ghost,
    required this.style,
    required this.ghostColour,
    required this.max,
    required this.multiline,
    required this.lines,
    required this.editable,
    required this.editing,
    required this.onStart,
    required this.onKeep,
    required this.onCancel,
    this.clamp,
  });

  @override
  State<PortfolioInPlace> createState() => _PortfolioInPlaceState();
}

class _PortfolioInPlaceState extends State<PortfolioInPlace> {
  final _text = TextEditingController();
  final _node = FocusNode();
  bool _done = false;

  @override
  void initState() {
    super.initState();
    _text.addListener(_fit);
    if (widget.editing) _begin();
  }

  @override
  void didUpdateWidget(PortfolioInPlace old) {
    super.didUpdateWidget(old);
    if (widget.editing && !old.editing) _begin();
    if (old.editing && !widget.editing) _keepLater(old.onKeep);
  }

  void _keepLater(ValueChanged<String> keep) {
    if (_done) return;
    _done = true;
    final text = _text.text.trim();
    WidgetsBinding.instance.addPostFrameCallback((_) => keep(text));
  }

  void _begin() {
    _done = false;
    _text.value = TextEditingValue(
        text: widget.value,
        selection:
            TextSelection(baseOffset: 0, extentOffset: widget.value.length));
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (mounted && widget.editing) _node.requestFocus();
    });
  }

  void _fit() {
    portfolioFit(_text, widget.max, newlines: widget.multiline);
    if (widget.multiline) setState(() {});
  }

  void _keep() {
    if (_done || !widget.editing) return;
    _done = true;
    widget.onKeep(_text.text.trim());
  }

  void _cancel() {
    if (_done) return;
    _done = true;
    widget.onCancel();
  }

  @override
  void dispose() {
    if (widget.editing) _keepLater(widget.onKeep);
    _text.dispose();
    _node.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final style = widget.style;
    if (widget.editing) {
      final line = (style.fontSize ?? 16) * (style.height ?? 1.2);
      final field = HouseTextField(
        key: ValueKey<String>('portfolio-field-${widget.id}'),
        controller: _text,
        focusNode: _node,
        bare: true,
        width: double.infinity,
        multiline: widget.multiline,
        topAlign: widget.multiline,
        style: style,
        padding: const EdgeInsets.symmetric(horizontal: 4, vertical: 2),
        onSubmitted: (_) => _keep(),
        onTapOutside: _keep,
        onCancelled: _cancel,
      );
      final near = widget.multiline && _text.text.length > widget.max * 0.8;
      return Focus(
        onKeyEvent: (_, event) {
          if (event is KeyDownEvent &&
              event.logicalKey == LogicalKeyboardKey.enter &&
              (!widget.multiline ||
                  ctrlHeld())) {
            _keep();
            return KeyEventResult.handled;
          }
          if (event is KeyDownEvent &&
              event.logicalKey == LogicalKeyboardKey.tab) {
            _keep();
          }
          return KeyEventResult.ignored;
        },
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          mainAxisSize: MainAxisSize.min,
          children: [
            SizedBox(
                height: widget.multiline ? line * widget.lines + 6 : line + 6,
                child: field),
            if (near)
              Text('${_text.text.length} / ${widget.max}',
                  textAlign: TextAlign.end,
                  style: portfolioMono(11, widget.ghostColour)),
          ],
        ),
      );
    }
    final empty = widget.value.isEmpty;
    if (empty && !widget.editable) return const SizedBox.shrink();
    final shown = Text(
      empty ? widget.ghost : widget.value,
      key: ValueKey<String>('portfolio-${widget.id}'),
      maxLines: widget.clamp ?? (widget.multiline ? null : 2),
      overflow: TextOverflow.ellipsis,
      style: empty ? style.copyWith(color: widget.ghostColour) : style,
    );
    if (!widget.editable) return shown;
    return HoverMark(
      onPressed: widget.onStart,
      ringRadius: 4,
      cursor: SystemMouseCursors.text,
      builder: (_, __) => GestureDetector(
        behavior: HitTestBehavior.opaque,
        onTap: widget.onStart,
        child: shown,
      ),
    );
  }
}

class PortfolioOnce extends StatefulWidget {
  final MotionSpec spec;
  final Widget Function(double t) builder;
  final VoidCallback? onDone;
  const PortfolioOnce(
      {super.key, required this.spec, required this.builder, this.onDone});

  @override
  State<PortfolioOnce> createState() => _PortfolioOnceState();
}

class _PortfolioOnceState extends State<PortfolioOnce>
    with SingleTickerProviderStateMixin {
  late final AnimationController _run =
      AnimationController(vsync: this, duration: widget.spec.duration)
        ..addListener(() => setState(() {}));

  @override
  void initState() {
    super.initState();
    _run.forward().whenComplete(() {
      if (mounted) widget.onDone?.call();
    });
  }

  @override
  void dispose() {
    _run.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) =>
      widget.builder(widget.spec.curve.transform(_run.value));
}
