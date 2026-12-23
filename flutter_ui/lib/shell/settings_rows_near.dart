import 'dart:math' as math;

import 'package:flutter/widgets.dart';

import 'settings_rows.dart';

const int settingsRowsPerBlock = 8;

Iterable<List<T>> settingsBlocks<T>(List<T> rows) sync* {
  for (var i = 0; i < rows.length; i += settingsRowsPerBlock) {
    yield rows.sublist(i, math.min(i + settingsRowsPerBlock, rows.length));
  }
}

class SettingsRowsNear extends StatefulWidget {
  final int count;
  final bool atOnce;
  final Listenable moved;
  final List<Widget> Function() rows;

  const SettingsRowsNear({
    super.key,
    required this.count,
    required this.atOnce,
    required this.moved,
    required this.rows,
  });

  @override
  State<SettingsRowsNear> createState() => _SettingsRowsNearState();
}

class _SettingsRowsNearState extends State<SettingsRowsNear> {
  late bool _built = widget.atOnce;

  @override
  void initState() {
    super.initState();
    if (!_built) _wait();
  }

  @override
  void didUpdateWidget(SettingsRowsNear old) {
    super.didUpdateWidget(old);
    if (_built) return;
    old.moved.removeListener(_look);
    if (widget.atOnce) {
      _built = true;
    } else {
      _wait();
    }
  }

  void _wait() {
    widget.moved.addListener(_look);
    WidgetsBinding.instance.addPostFrameCallback((_) => _look());
  }

  void _look() {
    if (_built || !mounted) return;
    final box = context.findRenderObject();
    final view = Scrollable.maybeOf(context)?.context.findRenderObject();
    if (box is! RenderBox || view is! RenderBox) return;
    if (!box.hasSize || !view.hasSize) return;
    final top = box.localToGlobal(Offset.zero, ancestor: view).dy;
    final margin = view.size.height / 2;
    if (top > view.size.height + margin || top + box.size.height < -margin) {
      return;
    }
    widget.moved.removeListener(_look);
    setState(() => _built = true);
  }

  @override
  void dispose() {
    widget.moved.removeListener(_look);
    super.dispose();
  }

  @override
  Widget build(BuildContext context) => _built
      ? Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: widget.rows(),
        )
      : SizedBox(height: widget.count * settingsRowHeight);
}
