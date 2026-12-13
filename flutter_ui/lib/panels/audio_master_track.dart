// The Audio timeline's **Master** track, pinned at the foot of the track list
// on both halves of the table (docs/impl/audio-timeline.md §5).
//
// The master's Volume is keyed in comp time, and its lane is the same lane
// every track has, with the master's own automation mode.

import 'package:flutter/foundation.dart' show ValueListenable;
import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/mixer.dart';
import 'package:provider/provider.dart';

import '../icons/icons.dart';
import '../icons/lumit_icon.dart' as glyph;
import '../icons/lumit_icons.dart';
import '../l10n/strings.dart';
import '../state/app_state.dart';
import '../state/timeline_columns.dart';
import '../state/ui_state.dart';
import '../widgets/controls.dart';
import 'audio_loudness.dart';
import 'audio_meters_feed.dart';
import 'automation_lane.dart';
import 'automation_mode_chip.dart';
import 'automation_pass_line.dart' show AutomationPassFeed;
import 'keyframe_controls_frb.dart' show scalarWithValueAt;
import 'loudness_commands.dart' show loudnessMenuRows;
import 'graph_maths.dart' show evaluateScalar;
import 'mixer_live.dart' show mixerRelease, mixerTouch;
import 'mixer_meter.dart' show DbWell, MeterBand;
import 'timeline_extras_frb.dart' show TimelineAxis, showMenuAt;
import 'volume_band_frb.dart';
import 'timeline_snap.dart' show SnapTarget;

/// The path the master's Volume lane keys are picked under, and the id its
/// height is kept by.
const String masterLaneId = 'master/volume';

Set<int> _laneSelection(Set<String> selected, String laneId) {
  final prefix = '$laneId#';
  return {
    for (final id in selected)
      if (id.startsWith(prefix))
        if (int.tryParse(id.substring(prefix.length)) case final i?) i,
  };
}

class MasterTrack {
  bool open = false;

  /// The master fader, keyed in comp time or a static level in dB, and its
  /// automation mode, read off the document once per revision.
  BridgeScalar scalar = const BridgeScalar.static_(0);
  BridgeAutomationMode mode = BridgeAutomationMode.read;

  BridgeLoudnessTarget? loudness;
  int? _revision;
  CompositionReference? _comp;

  bool get keyed => scalar is BridgeScalar_Keyframed;

  /// Read the master once per document revision. Called from the model's
  /// listener, which runs before the rebuild, so a build reads a field.
  void readLevel(CompositionReference? comp, int? revision) {
    if (comp == null) return;
    if (revision != null && revision == _revision && comp == _comp) return;
    _revision = revision;
    _comp = comp;
    try {
      scalar = comp.masterVolume();
      mode = comp.masterAutomationMode();
      loudness = comp.loudnessTarget();
    } catch (_) {
      // A comp that has gone keeps the last reading.
    }
  }

  AutomationLane lane(double rowHeight, Map<String, int> rows) =>
      AutomationLane(
        kind: LaneKind.volume,
        scalar: scalar,
        id: masterLaneId,
        rows: rows[masterLaneId] ?? automationLaneMinRows,
        rowHeight: rowHeight,
      );

  /// What the lane's band reads and writes. A drag while the master records
  /// goes to the live mix.
  BandTarget target(
          CompositionReference comp, ValueListenable<bool> playing) =>
      recordingBand(
        BandTarget(
          scalar: scalar,
          kind: BandKind.volume,
          scale: BandScale.fader,
          locked: false,
          id: 'master',
          write: (next) => writeLevel(comp, next),
        ),
        comp: comp,
        target: (layer: null, kind: LaneKind.volume, bus: null),
        mode: mode,
        playing: playing,
      );

  /// The Volume lane's time area under the mix, pinned and carried by the
  /// lanes' scroll, with no wave behind it: the mix is the row above. It
  /// boxes up its own keys, being outside the lanes' marquee.
  Widget laneArea(
    CompositionReference comp,
    ValueListenable<bool> playing, {
    required AutomationLane lane,
    required ScrollController hScroll,
    required TimelineAxis axis,
    required double fps,
    required (int, int) fpsExact,
    required ValueNotifier<Set<String>> picked,
    required void Function(String id, bool additive) onSelectKey,
    required AutomationPassFeed pass,
    List<SnapTarget> snapTargets = const [],
    bool magnet = true,
    required VoidCallback onChanged,
  }) =>
      PinnedLane(
        hScroll: hScroll,
        axis: axis,
        height: lane.height,
        child: ValueListenableBuilder<Set<String>>(
          valueListenable: picked,
          builder: (context, selected, _) => AutomationLaneArea(
            key: const ValueKey<String>('atl-master-lane-area'),
            snapTargets: snapTargets,
            magnet: magnet,
            lane: lane,
            target: target(comp, playing),
            pass: pass,
            comp: comp,
            axis: axis,
            fps: fps,
            fpsNum: fpsExact.$1,
            fpsDen: fpsExact.$2,
            height: lane.height,
            selected: _laneSelection(selected, lane.id),
            onSelectKey: (index, additive) =>
                onSelectKey('${lane.id}#$index', additive),
            onMarquee: (caught, additive) => picked.value = {
              if (additive) ...picked.value,
              for (final i in caught) '${lane.id}#$i',
            },
            onChanged: onChanged,
          ),
        ),
      );

  void writeLevel(CompositionReference comp, BridgeScalar next) =>
      comp.setMasterVolume(value: next);

  void showMenu(BuildContext context, CompositionReference comp, Offset at,
      {required int frame, required VoidCallback onChanged}) {
    final changed = keyed || scalar != const BridgeScalar.static_(0);
    showMenuAt<void>(
      context: context,
      position: at,
      width: 180,
      rows: (close) => [
        SubmenuRow(
          key: const ValueKey<String>('atl-master-automation'),
          closeParent: () => close(null),
          submenu: (dismiss) => FloatSurface(
            width: 130,
            child: Column(
              mainAxisSize: MainAxisSize.min,
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: automationModeRows(
                keyPrefix: 'atl-master-automation',
                current: mode,
                dismiss: dismiss,
                onPick: (next) {
                  comp.setMasterAutomationMode(mode: next);
                  onChanged();
                },
              ),
            ),
          ),
          child: MenuLabel(l10n.audioAutomation, ticked: false),
        ),
        MenuRow(
          key: const ValueKey<String>('atl-master-reset'),
          enabled: changed,
          onPressed: () {
            close(null);
            writeLevel(comp, scalarWithValueAt(scalar, 0, comp, frame));
            onChanged();
          },
          child: MenuLabel(l10n.audioResetVolume,
              enabled: changed, ticked: false),
        ),
        const MenuDivider(),
        ...loudnessMenuRows(
          context: context,
          app: Provider.of<LumitState>(context, listen: false),
          comp: comp,
          current: loudness,
          close: () => close(null),
          onChanged: onChanged,
        ),
      ],
    );
  }
}

class MasterOutlineRow extends StatelessWidget {
  final bool open;
  final VoidCallback onToggleOpen;

  final BridgeAutomationMode mode;
  final bool keyed;
  final ValueChanged<BridgeAutomationMode> onMode;

  final void Function(Offset) onMenu;

  const MasterOutlineRow({
    super.key,
    required this.open,
    required this.onToggleOpen,
    required this.mode,
    required this.keyed,
    required this.onMode,
    required this.onMenu,
  });

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    return Container(
      key: const ValueKey<String>('atl-master-row'),
      height: t.density.laneRow,
      decoration: BoxDecoration(
        color: t.surface1,
        border: Border(top: BorderSide(color: t.hairlineStrong)),
      ),
      padding: const EdgeInsets.only(left: outlineGap, right: 6),
      child: Row(
        children: [
          LumitTooltip(
            message: open ? l10n.tipHideProperties : l10n.tipProperties,
            child: HoverMark(
              builder: (context, lit) => GestureDetector(
                key: const ValueKey<String>('atl-master-twirl'),
                behavior: HitTestBehavior.opaque,
                onTap: onToggleOpen,
                child: SizedBox(
                  width: 16,
                  height: t.density.laneRow,
                  child: Center(
                    child: TwirlTurn(
                      open: open,
                      child: glyph.LumitIcon(
                        open ? LumitIcons.collapse : LumitIcons.expand,
                        size: iconSize,
                        colour: open
                            ? t.textPrimary
                            : Color.lerp(t.textMuted, t.textPrimary, lit),
                      ),
                    ),
                  ),
                ),
              ),
            ),
          ),
          const SizedBox(width: 4),
          Expanded(
            child: GestureDetector(
              behavior: HitTestBehavior.translucent,
              onSecondaryTapUp: (d) => onMenu(d.globalPosition),
              child: Row(
                children: [
                  glyph.LumitIcon(LumitIcons.audio,
                      size: iconSize, colour: t.textPrimary),
                  const SizedBox(width: 6),
                  Expanded(
                    child: Text(
                      l10n.mixerMaster,
                      key: const ValueKey<String>('atl-master-name'),
                      style: t.body.copyWith(color: t.textPrimary),
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                    ),
                  ),
                ],
              ),
            ),
          ),
          const SizedBox(width: outlineGap),
          AutomationModeChip(
              id: 'master', mode: mode, keyed: keyed, onPick: onMode),
        ],
      ),
    );
  }
}

class MasterMonitor extends StatelessWidget {
  const MasterMonitor({
    super.key,
    required this.track,
    required this.feed,
    required this.comp,
    required this.ui,
    required this.onChanged,
  });

  final MasterTrack track;
  final AudioMeterFeed feed;
  final CompositionReference comp;
  final LumitUiState ui;
  final VoidCallback onChanged;

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    return Container(
      height: t.density.laneRow,
      padding: const EdgeInsets.symmetric(horizontal: 8),
      decoration: BoxDecoration(
        color: t.surface1,
        border: Border(top: BorderSide(color: t.hairlineStrong)),
      ),
      child: LayoutBuilder(builder: (context, box) => Row(
        children: [
          ListenableBuilder(
            listenable: Listenable.merge([
              feed.positions,
              if (track.keyed) ui.playheadFrame,
            ]),
            builder: (context, _) => DbWell(
              db: feed.positions.value['']?.volumeDb ??
                  evaluateScalar(track.scalar, ui.playheadFrame.value / ui.model.fps),
              onCommit: (db) {
                const target = BridgeMixTarget.master();
                mixerTouch(comp, target, db);
                mixerRelease(comp, target, ui);
                onChanged();
              },
            ),
          ),
          const SizedBox(width: 8),
          Expanded(
            child: Align(
              alignment: Alignment.centerLeft,
              child: SizedBox(
                width: box.maxWidth >= 290 ? 160 : 90,
                child: RotatedBox(
                  quarterTurns: 1,
                  child: MeterBand(stripId: '', feed: feed),
                ),
              ),
            ),
          ),
          if (box.maxWidth >= 250)
            LoudnessReadout(feed: feed, layout: LoudnessLayout.integrated,
                target: track.loudness?.lufs),
        ],
      )),
    );
  }
}

/// A lane pinned under the lanes' scroll: [child] is laid out the full width
/// of the axis and carried left by however far the lanes are scrolled, so its
/// curve lines up with the ruler above while the row stays put.
class PinnedLane extends StatelessWidget {
  final ScrollController hScroll;
  final TimelineAxis axis;
  final double height;
  final Widget child;

  const PinnedLane({
    super.key,
    required this.hScroll,
    required this.axis,
    required this.height,
    required this.child,
  });

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    return SizedBox(
      height: height,
      child: ColoredBox(
        color: t.m.timeline.ground,
        child: AnimatedBuilder(
          animation: hScroll,
          builder: (context, _) => ClipRect(
            child: Stack(
              children: [
                Positioned(
                  left: -(hScroll.hasClients ? hScroll.offset : 0.0),
                  top: 0,
                  bottom: 0,
                  width: axis.width,
                  child: child,
                ),
              ],
            ),
          ),
        ),
      ),
    );
  }
}
