import 'dart:async';

import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/src/rust/api/drive.dart';
import 'package:lumit_flutter/src/rust/api/graph.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:provider/provider.dart';
import 'package:uuid/uuid.dart';

import '../state/dropper.dart' show srgbEncode;
import '../theme/theme.dart';
import '../widgets/controls.dart';
import 'graph_panel.dart' show portInk;

typedef _Levels = Map<UuidValue, BridgeDriverLevel>;

class DriverLevels extends StatefulWidget {
  const DriverLevels({
    super.key,
    required this.layer,
    required this.active,
    required this.child,
  });

  final LayerReference layer;
  final bool active;
  final Widget child;

  @override
  State<DriverLevels> createState() => _DriverLevelsState();
}

class _DriverLevelsState extends State<DriverLevels> {
  final ValueNotifier<_Levels> _levels = ValueNotifier(const {});
  LumitUiState? _ui;
  late bool _still;
  bool _shown = false;
  bool _reading = false;
  bool _moved = false;

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    _still = MediaQuery.disableAnimationsOf(context) ||
        ThemeScope.of(context).motion.isStill;
    final shown = TickerMode.valuesOf(context).enabled;
    if (shown && !_shown) {
      WidgetsBinding.instance.addPostFrameCallback((_) => _read());
    }
    _shown = shown;
    if (_ui != null) return;
    final ui = _ui = Provider.of<LumitUiState>(context, listen: false);
    ui.playheadFrame.addListener(_read);
    ui.playing.addListener(_read);
    ui.model.addListener(_read);
  }

  @override
  void didUpdateWidget(DriverLevels old) {
    super.didUpdateWidget(old);
    if (old.layer != widget.layer || widget.active && !old.active) {
      WidgetsBinding.instance.addPostFrameCallback((_) => _read());
    }
  }

  @override
  void dispose() {
    _ui?.playheadFrame.removeListener(_read);
    _ui?.playing.removeListener(_read);
    _ui?.model.removeListener(_read);
    _levels.dispose();
    super.dispose();
  }

  Future<void> _read() async {
    final ui = _ui;
    if (!mounted || ui == null || !widget.active) return;
    if (!_shown || _still && ui.playing.value) return;
    if (_reading) {
      _moved = true;
      return;
    }
    _reading = true;
    do {
      _moved = false;
      final layer = widget.layer;
      List<BridgeDriverLevel> read;
      try {
        read = await driverLevels(layer: layer, frame: ui.playheadFrame.value);
      } catch (_) {
        read = const [];
      }
      if (mounted && layer == widget.layer) {
        _levels.value = {for (final l in read) l.driver: l};
      }
    } while (mounted && _moved);
    _reading = false;
  }

  @override
  Widget build(BuildContext context) =>
      _LevelScope(levels: _levels, child: widget.child);
}

class _LevelScope extends InheritedWidget {
  const _LevelScope({required this.levels, required super.child});

  final ValueNotifier<_Levels> levels;

  @override
  bool updateShouldNotify(_LevelScope old) => levels != old.levels;
}

class DriverLevelBar extends StatelessWidget {
  const DriverLevelBar({super.key, required this.driver});

  final UuidValue driver;

  @override
  Widget build(BuildContext context) => Padding(
        padding: const EdgeInsets.only(right: 4),
        child: RepaintBoundary(
          child: SizedBox(
            width: 92,
            height: 4,
            child: ValueListenableBuilder(
              valueListenable: context
                  .dependOnInheritedWidgetOfExactType<_LevelScope>()!
                  .levels,
              builder: (context, levels, _) => switch (levels[driver]) {
                null => const SizedBox.shrink(),
                final level => HouseProgressBar(
                    fraction: level.fill,
                    eased: false,
                    colour: switch (level.colour) {
                      null => portInk(
                          ThemeScope.of(context).theme, BridgePortType.number),
                      final c => documentColour(srgbEncode(c[0]),
                          srgbEncode(c[1]), srgbEncode(c[2]), 0xff),
                    },
                  ),
              },
            ),
          ),
        ),
      );
}
