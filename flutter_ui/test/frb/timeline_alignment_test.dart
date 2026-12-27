// The Timeline's two halves, as a user sees them: one table.
//
// **Why this file exists.** `timeline_panel_frb.dart` builds the outline and the
// lane area as two separate trees inside two separate vertical scrollables, kept
// in step by a shared `blockHeights` list and a scroll mirror. A refactor is
// planned that merges them into one row-per-layer tree in a single scrollable.
// Nothing currently fails if that merge quietly breaks the alignment, because no
// test builds the panel and *measures* it.
//
// So every claim here is about geometry a user could point at — a name and its
// bar sharing a top edge, both sides moving together when the table scrolls, the
// playhead standing where the clock says — and never about which widget class or
// which controller produces it. These must pass before the refactor and after
// it; a test that names `_Outline`, `_vOutline`, or "the second scroll view"
// would only be measuring today's implementation.

import 'package:flutter/gestures.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/panels/timeline_extras_frb.dart';
import 'package:lumit_flutter/panels/timeline_panel_frb.dart';
import 'package:lumit_flutter/panels/timeline_key_lane_frb.dart';
import 'package:lumit_flutter/panels/timeline_metrics_frb.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/state/comp_time.dart';
import 'package:lumit_flutter/state/timeline_columns.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/theme/theme.dart';

import 'frb_test_support.dart';
import 'timeline_panel_frb_test.dart' show openFold;

void main() {
  setUpAll(initEngineForTests);

  group('Timeline alignment (frb)', () {
    ({LumitState state, LumitUiState uiState, CompositionReference comp})
        withComp() {
      final p = freshProject();
      final comp = p.state.project!.newComposition(name: 'Scene');
      p.uiState.setSelectedComp(comp);
      return (state: p.state, uiState: p.uiState, comp: comp);
    }

    // The outline alone is 800 px of columns; the default 800×600 surface would
    // push its right edge (and the lanes) off screen. Height is a parameter
    // because the scrolling claims need a viewport shorter than the stack.
    Future<void> mount(WidgetTester tester, dynamic p,
        {double height = 600,
        DensityTokens density = DensityTokens.regular,
        ThemeShape shape = ThemeShape.studio}) async {
      tester.view.physicalSize = Size(1280, height);
      tester.view.devicePixelRatio = 1.0;
      addTearDown(tester.view.reset);
      await tester.pumpWidget(hostPanel(
        child: const TimelinePanelFrb(),
        state: p.state as LumitState,
        uiState: p.uiState as LumitUiState,
        size: Size(1280, height),
        density: density,
        shape: shape,
      ));
      await tester.pump();
    }

    String idOf(LayerReference l) => l.internallayerId.toString();

    Rect outlineRow(WidgetTester tester, LayerReference l) =>
        tester.getRect(find.byKey(ValueKey<String>('tl-row-${idOf(l)}')));

    Rect laneBar(WidgetTester tester, LayerReference l) =>
        tester.getRect(find.byKey(ValueKey<String>('tl-bar-${idOf(l)}')));

    void expectLevel(WidgetTester tester, LayerReference l, {String? why}) {
      final row = outlineRow(tester, l);
      final bar = laneBar(tester, l);
      expect(bar.top, closeTo(row.top, 0.5),
          reason: why ?? 'the name and the bar share a top edge');
      expect(bar.height, closeTo(row.height, 0.5),
          reason: why ?? 'and are the same height');
    }

    /// A mouse wheel notch over [at]. The panel hands a plain wheel to the
    /// scrollable — this is how the table is scrolled, on either side.
    Future<void> wheel(WidgetTester tester, Offset at, double dy) async {
      final pointer = TestPointer(1, PointerDeviceKind.mouse);
      await tester.sendEventToBinding(pointer.hover(at));
      await tester.sendEventToBinding(pointer.scroll(Offset(0, dy)));
      await tester.pump();
    }

    /// The same wheel with a modifier held: Ctrl zooms time, Shift scrolls the
    /// lanes sideways (docs/07 §4.6).
    Future<void> modifiedWheel(WidgetTester tester, LogicalKeyboardKey key,
        Offset at, double dy) async {
      await tester.sendKeyDownEvent(key);
      await wheel(tester, at, dy);
      await tester.sendKeyUpEvent(key);
      await tester.pump();
    }

    /// 2. **A fold-out opens on both sides at once.** This is what
    /// `blockHeights` exists to guarantee: the lane side must reserve exactly
    /// the room the outline's property rows take, or every layer below the
    /// opened one sits at a different height on the two sides.
    testWidgets('opening a layer\'s properties moves both halves equally',
        (tester) async {
      final p = withComp();
      // Bottom to top: [top, middle, bottom] as drawn.
      final bottom = p.comp.addSolidLayer();
      final middle = p.comp.addSolidLayer();
      final top = p.comp.addSolidLayer();
      p.uiState.model.refresh();
      await mount(tester, p);

      final beforeRow = outlineRow(tester, bottom).top;
      final beforeBar = laneBar(tester, bottom).top;
      expect(find.text('Transform'), findsNothing);

      await tester
          .tap(find.byKey(ValueKey<String>('tl-twirl-${idOf(middle)}')));
      await tester.pumpAndSettle();

      expect(find.text('Transform'), findsOneWidget,
          reason: 'the fold-out opened');
      final lanes = find.byKey(ValueKey<String>('tl-lanes-${idOf(middle)}'));
      expect(lanes, findsOneWidget,
          reason: 'the lane side has a block for the fold-out rows');

      final shiftRow = outlineRow(tester, bottom).top - beforeRow;
      final shiftBar = laneBar(tester, bottom).top - beforeBar;
      expect(shiftRow, greaterThan(0), reason: 'the layer below moved down');
      expect(shiftBar, closeTo(shiftRow, 0.5),
          reason: 'and moved down by exactly as much on the lane side');

      final laneRect = tester.getRect(lanes);
      expect(laneRect.top, closeTo(laneBar(tester, middle).bottom, 0.5),
          reason: 'the lanes start where the layer\'s own bar ends');
      expect(laneRect.height, closeTo(shiftRow, 0.5),
          reason: 'the lanes are exactly as tall as the outline\'s new rows');

      for (final l in [top, middle, bottom]) {
        expectLevel(tester, l, why: 'still level after the twirl');
      }
    });

    /// 3. **A Sequence layer's open view keeps the stack level.** Its outline
    /// side is a blank spacer (`sequenceExtra`) while its lane side draws real
    /// clips: two different widgets that must agree on one height, which is
    /// exactly the sort of pairing a merge is liable to drop.
    testWidgets('an open Sequence view keeps the layers below it level',
        (tester) async {
      final p = withComp();
      final below = p.comp.addSolidLayer();
      final seq = p.comp.addSequenceLayer();
      final above = p.comp.addSolidLayer();
      p.uiState.model.refresh();
      await mount(tester, p);

      final beforeRow = outlineRow(tester, below).top;

      // Double-clicking a Sequence layer's bar opens its view. Retried,
      // because the first tap selects and can rebuild the row under the
      // second tap - on a loaded runner the rebuild lands between the two
      // and the gesture reads as two singles. The retry re-issues the
      // GESTURE; every assertion about what the open view looks like below
      // is as strict as it ever was.
      final bar = find.byKey(ValueKey<String>('tl-bar-body-${idOf(seq)}'));
      final room = find.byKey(ValueKey<String>('tl-seq-room-${idOf(seq)}'));
      for (var attempt = 0; attempt < 3; attempt++) {
        await tester.tap(bar);
        await tester.pump(const Duration(milliseconds: 30));
        await tester.tap(bar);
        await tester.pumpAndSettle();
        await settleFrb(tester, until: () => room.evaluate().isNotEmpty);
        if (room.evaluate().isNotEmpty) break;
        await tester.pump(const Duration(milliseconds: 400));
      }
      final view = find.byKey(ValueKey<String>('tl-seq-${idOf(seq)}'));
      expect(room, findsOneWidget,
          reason: 'the outline leaves the view its room');
      expect(view, findsOneWidget, reason: 'the lanes draw the view');
      expect(tester.getRect(room).height,
          closeTo(tester.getRect(view).height - _seqOwnRow, 0.5),
          reason:
              'the spacer holds everything the view added below the bar row');

      expect(outlineRow(tester, below).top, greaterThan(beforeRow));
      expectLevel(tester, below, why: 'below an open Sequence view');
      expectLevel(tester, above, why: 'above an open Sequence view');
    });

    testWidgets('scrolling one side carries the other with it', (tester) async {
      final p = withComp();
      final layers = [
        for (var i = 0; i < 20; i++) p.comp.addSolidLayer(),
      ];
      p.uiState.model.refresh();
      await mount(tester, p, height: 300);

      final probe = layers.first;
      final laneAt = laneBar(tester, layers.last).center;
      final outlineAt = outlineRow(tester, layers.last).center;

      final startRow = outlineRow(tester, probe).top;
      await wheel(tester, laneAt, 120);
      final afterLaneRow = outlineRow(tester, probe).top;
      expect(afterLaneRow, lessThan(startRow - 1),
          reason: 'a wheel over the lanes scrolled the outline too');
      expectLevel(tester, probe, why: 'after scrolling from the lane side');

      await wheel(tester, outlineAt, 120);
      final afterOutlineRow = outlineRow(tester, probe).top;
      expect(afterOutlineRow, lessThan(afterLaneRow - 1),
          reason: 'a wheel over the outline scrolled the lanes too');
      expectLevel(tester, probe, why: 'after scrolling from the outline side');

      for (final l in layers) {
        expectLevel(tester, l, why: 'after scrolling');
      }
    });

    testWidgets(
        'scrolling sideways moves the lanes, the ruler and the cache'
        ' bar, and never the outline', (tester) async {
      final p = withComp();
      final layers = [
        for (var i = 0; i < 20; i++) p.comp.addSolidLayer(),
      ];
      p.uiState.model.refresh();
      await mount(tester, p, height: 300);

      final ruler = find.byKey(const ValueKey('tl-ruler'));
      final cache = find.byKey(const ValueKey('tl-cache-bar'));
      final probe = layers.last;

      // Zoom in, or there is nothing to scroll sideways: at zoom 1 the whole
      // comp fits the lane viewport.
      final laneAt = laneBar(tester, probe).center;
      for (var i = 0; i < 8; i++) {
        await modifiedWheel(tester, LogicalKeyboardKey.controlLeft, laneAt, -1);
      }
      await tester.pumpAndSettle();

      final rowBefore = outlineRow(tester, probe);
      final barBefore = laneBar(tester, probe);
      final rulerBefore = tester.getRect(ruler);
      final cacheBefore = tester.getRect(cache);

      await modifiedWheel(tester, LogicalKeyboardKey.shiftLeft, laneAt, 120);
      await tester.pumpAndSettle();

      final barAfter = laneBar(tester, probe);
      expect(barAfter.left, lessThan(barBefore.left - 1),
          reason: 'the lanes scrolled sideways');
      expect(outlineRow(tester, probe).left, closeTo(rowBefore.left, 0.5),
          reason: 'the outline did not budge');
      expect(outlineRow(tester, probe).top, closeTo(rowBefore.top, 0.5),
          reason: 'and did not move vertically either');
      expect(tester.getRect(ruler).left - rulerBefore.left,
          closeTo(barAfter.left - barBefore.left, 0.5),
          reason: 'the ruler shares the lanes\' horizontal viewport');
      expect(tester.getRect(cache).left - cacheBefore.left,
          closeTo(barAfter.left - barBefore.left, 0.5),
          reason: 'so does the cache bar');
      expectLevel(tester, probe, why: 'after a sideways scroll');

      await wheel(tester, laneAt, 120);
      expect(tester.getRect(ruler).top, closeTo(rulerBefore.top, 0.5),
          reason: 'the ruler does not scroll with the rows');
      expect(tester.getRect(cache).top, closeTo(cacheBefore.top, 0.5),
          reason: 'nor does the cache bar');
    });

    testWidgets('the playhead spans the lanes and stands at the current time',
        (tester) async {
      final p = withComp();
      final layers = [
        for (var i = 0; i < 3; i++) p.comp.addSolidLayer(),
      ];
      p.uiState.playheadFrame.value = 0;
      p.uiState.model.refresh();
      await mount(tester, p);

      final frames = p.comp.durationFrames();
      final ruler = tester.getRect(find.byKey(const ValueKey('tl-ruler')));
      Rect playhead() => tester.getRect(find.byType(PlayheadMarker));

      // The marker is centred on its frame, and the axis is the ruler's own
      // span *inside its padding* (docs/15 §12A.1) — so the clock and the
      // picture agree, and frame zero has a few pixels to its left to hang a
      // handle in.
      const pad = TimelineAxis.pad;
      final span = ruler.width - pad * 2;
      expect(playhead().center.dx, closeTo(ruler.left + pad, 1.0),
          reason: 'frame zero stands a padding in from the edge of the ruler');
      expect(playhead().left, greaterThan(ruler.left),
          reason: 'and the whole head is inside the ruler, so it can be seen');

      p.uiState.playheadFrame.value = frames ~/ 2;
      await tester.pump();
      expect(playhead().center.dx,
          closeTo(ruler.left + pad + span * (frames ~/ 2) / frames, 1.0),
          reason: 'half way along the comp is half way along the axis');

      final marker = playhead();
      expect(marker.top, lessThan(ruler.bottom),
          reason: 'the playhead starts up in the ruler');
      expect(marker.bottom, greaterThan(laneBar(tester, layers.first).bottom),
          reason: 'and carries on past the last row');
    });

    /// 6b. **The ruler is one band, the height of the outline's two chrome
    /// rows** (docs/15 §12A.1). The clock's labels sit near its top and
    /// the markers stand on its floor, and nothing is ruled off between them.
    ///
    /// **The highlight is the second row's; the handles are both rows'.**
    /// An earlier rule gave the highlight the whole height too, and the owner
    /// reversed that half after living with it: a wash over the clock makes
    /// the numbers harder to read and says nothing the lower row was not
    /// already saying. The handles keep the full reach, because a handle is a
    /// thing to take hold of and it should stand where the hand is.
    testWidgets('the highlight is the ruler\'s second row, the handles both',
        (tester) async {
      final p = withComp();
      p.comp.addAdjustmentLayer();
      p.comp.setWorkArea(
        span: BridgeSpan(
          inPoint: p.comp.timeOfFrame(frame: 10),
          outPoint: p.comp.timeOfFrame(frame: 60),
          startOffset: p.comp.timeOfFrame(frame: 0),
        ),
      );
      p.uiState.playheadFrame.value = 0;
      p.uiState.model.refresh();
      await mount(tester, p);

      final ruler = tester.getRect(find.byKey(const ValueKey('tl-ruler')));
      final waist = ruler.top + ruler.height / 2;

      final band = tester.getRect(find.byKey(const ValueKey('tl-work-area')));
      expect(band.top, greaterThan(waist),
          reason: 'the band sits in the lower row');
      expect(band.height, closeTo(workAreaBandHeight, 0.5));
      expect(band.bottom, lessThan(ruler.bottom),
          reason: 'and stands clear of the cache line under it');

      for (final end in const ['start', 'end']) {
        final handle =
            tester.getRect(find.byKey(ValueKey<String>('tl-work-$end')));
        expect(handle.top, closeTo(ruler.top, 0.5),
            reason: 'the $end handle can be taken hold of from the top');
        expect(handle.bottom, closeTo(ruler.bottom, 0.5),
            reason: 'and all the way to the floor');
        expect(handle.top, lessThan(band.top),
            reason: 'the $end handle stands above the highlight it moves');
      }

      final head = tester.getRect(find.byType(PlayheadMarker).first);
      expect(head.top, closeTo(ruler.top, 0.5),
          reason: 'the playhead head is in the upper half, with the clock');
    });

    testWidgets('the axis pads both ends, ruler and lanes alike',
        (tester) async {
      final p = withComp();
      final layer = p.comp.addAdjustmentLayer();
      p.comp.setWorkArea(
        span: BridgeSpan(
          inPoint: p.comp.timeOfFrame(frame: 0),
          outPoint: p.comp.timeOfFrame(frame: 40),
          startOffset: p.comp.timeOfFrame(frame: 0),
        ),
      );
      p.uiState.model.refresh();
      await mount(tester, p);

      final ruler = tester.getRect(find.byKey(const ValueKey('tl-ruler')));
      final row =
          tester.getRect(find.byKey(ValueKey<String>('tl-bar-${idOf(layer)}')));
      final bar = tester
          .getRect(find.byKey(ValueKey<String>('tl-bar-body-${idOf(layer)}')));

      expect(row.left, closeTo(ruler.left, 0.5),
          reason: 'the lane row and the ruler are the same width');
      expect(bar.left, closeTo(row.left + TimelineAxis.pad, 0.5),
          reason: 'the lanes carry the same padding the ruler has');
      expect(bar.right, closeTo(row.right - TimelineAxis.pad, 0.5),
          reason: 'and the far end is padded too');

      final handle =
          tester.getRect(find.byKey(const ValueKey('tl-work-start')));
      expect(handle.left, greaterThanOrEqualTo(ruler.left - 0.5),
          reason: 'the handle on the first frame is grabbable');
      expect(handle.center.dx, closeTo(ruler.left + TimelineAxis.pad, 0.5),
          reason: 'and centred on frame zero');
    });

    testWidgets('the work-area wash spans every row', (tester) async {
      final p = withComp();
      final layers = [
        for (var i = 0; i < 3; i++) p.comp.addSolidLayer(),
      ];
      p.uiState.model.refresh();
      await mount(tester, p);

      final wash = find.byWidgetPredicate(
          (w) => w is CustomPaint && w.painter is WorkAreaGroundPainter);
      expect(wash, findsWidgets,
          reason: 'the lanes are washed by the work area');
      final rect = tester.getRect(wash.first);
      final ruler = tester.getRect(find.byKey(const ValueKey('tl-ruler')));

      expect(rect.width, closeTo(ruler.width, 0.5),
          reason: 'the wash covers the whole time axis, not one row');
      expect(rect.top, lessThan(laneBar(tester, layers.last).top + 0.5));
      expect(
          rect.bottom, greaterThan(laneBar(tester, layers.first).bottom - 0.5));
    });

    /// **And it stops where the composition does** (owner, 2026-08-24). The
    /// wash's *widget* is the whole lane area, which is [TimelineAxis.pad]
    /// wider than the comp at each end — that pad is grab room for a handle on
    /// the first or last frame, not composition. What it paints has to be the
    /// comp: the band used to run from the lane area's own left edge, six
    /// pixels before frame zero, while the ruler's band was laid out from
    /// `xOf(start)` and started in the right place. On a comp with no work
    /// area set — which is most of them — that put the band's own colour in
    /// the pad at both ends and made the strip look longer than the comp.
    ///
    /// Pinned at the painter, because the widget still fills the area: what
    /// changed is the clip, and the clip is where frame zero is.
    testWidgets('the work-area band starts at frame zero, not at the edge',
        (tester) async {
      final p = withComp();
      p.comp.addSolidLayer();
      p.uiState.model.refresh();
      await mount(tester, p);

      final wash = find.byWidgetPredicate(
          (w) => w is CustomPaint && w.painter is WorkAreaGroundPainter);
      final paint = tester.widgetList<CustomPaint>(wash).first;
      final painter = paint.painter! as WorkAreaGroundPainter;
      final area = tester.getRect(wash.first);

      expect(painter.compStartX, closeTo(TimelineAxis.pad, 0.01),
          reason: 'the band begins at frame zero, one pad in from the edge');
      expect(painter.compEndX, closeTo(area.width - TimelineAxis.pad, 0.01),
          reason: 'and ends at the comp\'s end, a pad short of the far edge');

      expect(
          wash.first,
          paints
            ..clipRect(
                rect: Rect.fromLTRB(
                    painter.compStartX, 0, painter.compEndX, area.height)));
    });

    /// 7. **A reorder drag lands the layer where the drop said it would.** The
    /// arithmetic has its own tests (`timeline_drag_test.dart`); what is
    /// untested is that the widget honours it — and that the row lands level
    /// afterwards rather than merely being renumbered.
    testWidgets('dragging a layer\'s name down reorders the stack',
        (tester) async {
      final p = withComp();
      final bottom = p.comp.addSolidLayer();
      final middle = p.comp.addSolidLayer();
      final top = p.comp.addSolidLayer();
      p.uiState.model.refresh();
      await mount(tester, p);

      // Two full rows down: past the midpoint of both blocks below it, which is
      // the slot rule `layerDragTarget` uses. The first move only buys the
      // touch slop — the drag has not begun until it is crossed, so the travel
      // that decides the slot is what comes after it.
      final rowHeight = outlineRow(tester, top).height;
      final g = await tester.startGesture(tester
          .getCenter(find.byKey(ValueKey<String>('tl-name-${idOf(top)}'))));
      await g.moveBy(const Offset(0, kTouchSlop + 2));
      await tester.pump();
      await g.moveBy(Offset(0, rowHeight * 2));
      await tester.pump();
      await g.up();
      await tester.pumpAndSettle();

      for (final l in [top, middle, bottom]) {
        expectLevel(tester, l, why: 'after a reorder drag');
      }
      expect(outlineRow(tester, top).top,
          greaterThan(outlineRow(tester, bottom).top),
          reason: 'it is drawn where the document says it is');
    });

    testWidgets('a lane row draws its bar centred in it', (tester) async {
      final p = withComp();
      final layer = p.comp.addSolidLayer();
      p.uiState.model.refresh();
      await mount(tester, p);

      final row = laneBar(tester, layer);
      final bar = tester
          .getRect(find.byKey(ValueKey<String>('tl-bar-body-${idOf(layer)}')));
      expect(bar.center.dy, closeTo(row.center.dy, 0.5),
          reason: 'and is centred in the row, ground above and below');
    });

    /// 10b. **A bar carries no name unless the setting asks for one** (the
    /// owner's ruling), and when it does the label is **Hanken at 10**
    /// (§7.1) — the mockup's own size, and the face §7.1 gives
    /// everything the *user* named. It was mono at 11, which is the row the
    /// axis numbers keep.
    ///
    /// The default is the half of this that matters: the mockups draw the
    /// name on every bar, and the ruling from desktop testing is that it says
    /// the outline's own column of names a second time.
    testWidgets('a bar is unlabelled by default and Hanken at 10 when asked',
        (tester) async {
      final p = withComp();
      final layer = p.comp.addSolidLayer();
      p.uiState.model.refresh();
      await mount(tester, p);

      final name = find.byKey(ValueKey<String>('tl-bar-name-${idOf(layer)}'));
      expect(name, findsNothing,
          reason: 'names on bars are off until they are asked for');

      p.uiState.workspace.interface.layerNamesOnBars = true;
      await mount(tester, p);

      final label = tester.renderObject<RenderParagraph>(name).text.style!;
      expect(label.fontSize, 10);
      expect(label.fontFamily, LumitTheme.fontFamily,
          reason: 'a layer\'s own name is sentence-case Hanken, not mono');
    });

    /// 10b-bis. **Both halves rule their rows on the same pixel** (a sibling
    /// fix, reported from desktop as "the outline's dividers look 2px
    /// and faint where the lanes' look crisp").
    ///
    /// The lane side draws its seams inside the scrolled content, so they fall
    /// on whole multiples of the row height. The outline side draws on an
    /// overlay pinned to the panel and carries the scroll in a phase instead —
    /// and a scroll offset is almost never a whole number, so its seams were
    /// landing on fractions of a pixel and a 1px line drawn at y = 21.8 paints
    /// as two rows of grey rather than one row of hairline.
    ///
    /// The claim is parity: the same rows, ruled at the same offsets, whatever
    /// the phase.
    test('the outline and the lanes rule their rows on the same pixel', () {
      const step = 23.0;
      // The lane side: no phase, because it draws inside the scrolled
      // content. Every seam is a whole pixel plus the half a 1px stroke needs
      // to fill one row of pixels rather than straddle two.
      final lanes = rowSeamOffsets(step: step, height: 200);
      expect(lanes, isNotEmpty);
      for (final y in lanes) {
        expect(y + 0.5, closeTo((y + 0.5).roundToDouble(), 1e-9),
            reason: 'the lane seams are crisp, and always were');
      }
      for (final scroll in [0.0, 0.3, 7.5, 11.9, 22.4]) {
        final outline =
            rowSeamOffsets(step: step, height: 200, phase: -(scroll % step));
        expect(outline, isNotEmpty);
        for (final y in outline) {
          expect(y + 0.5, closeTo((y + 0.5).roundToDouble(), 1e-9),
              reason: 'a seam at scroll $scroll must not land on a fraction');
        }
      }
      final blanked =
          rowSeamOffsets(step: step, height: 200, blanks: [(23, 92)]);
      expect(blanked.where((y) => (y - 45.5).abs() < 0.01), isEmpty);
      expect(blanked.where((y) => (y - 22.5).abs() < 0.01), isNotEmpty);
    });

    /// 10b-ter. **Both halves rule the same physical pixel at any scroll
    /// offset** (owner, 2026-08-31: "adjust the timeline height made the
    /// divider lines between the outline and lane area not match up").
    ///
    /// The outline's overlay is pinned to the panel and carries the scroll as
    /// a phase; the lane's rides the scrolled content and is then translated
    /// by the offset. Each rounds to its own pixel grid — so at a
    /// *fractional* offset, which is exactly what clamping to a fractional
    /// `maxScrollExtent` after a panel-height drag leaves behind, the two
    /// grids disagreed by up to half a pixel and every seam split in two.
    /// The lane painter now hands `rowSeamOffsets` its device origin, so both
    /// halves round where the line will be seen.
    test('the two halves rule the same pixel at any scroll offset', () {
      const step = 23.0;
      for (final scroll in [0.0, 7.5, 10.4, 22.9, 61.37, 287.3]) {
        final outline = rowSeamOffsets(
            step: step, height: 200, phase: -(scroll % step));
        final lanes = [
          for (final y in rowSeamOffsets(
              step: step, height: 200 + scroll, origin: -(scroll % 1.0)))
            y - scroll,
        ];
        for (final y in lanes.where((y) => y > 0 && y <= 200 - step)) {
          expect(
              outline.where((o) => (o - y).abs() < 1e-6), isNotEmpty,
              reason: 'at scroll $scroll a lane seam at $y has no outline '
                  'seam on the same pixel: outline $outline');
        }
      }
    });

    /// 10c-bis. **The layer search stands at whatever its row states.**
    ///
    /// Under **Regular** the row is 24 and states 20, and every control in it
    /// — this well, the two readouts, the three mode tabs — takes that number,
    /// which is what the owner's "grow the hit targets to match" means.
    testWidgets('the layer search stands at the height its row states',
        (tester) async {
      final p = withComp();
      p.comp.addSolidLayer();
      p.uiState.model.refresh();
      await mount(tester, p);
      final grown = DensityTokens.regular.timelineChromeControl!;
      expect(tester.getRect(find.byKey(const ValueKey('tl-search'))).height,
          closeTo(grown, 0.5),
          reason: 'Regular\'s taller row grows the well with it');
      expect(tester.getRect(find.byKey(const ValueKey('tl-mode-tabs'))).height,
          closeTo(grown, 0.5),
          reason: 'and the mode tabs the owner named, to the same number');
      expect(tester.getRect(find.byKey(const ValueKey('tl-timecode'))).height,
          closeTo(grown, 0.5),
          reason: 'and the clock, so the whole row stands level');
    });

    testWidgets('a matte set carries its toggles without crowding the blend',
        (tester) async {
      final p = withComp();
      final source = p.comp.addSolidLayer();
      final gated = p.comp.addSolidLayer();
      gated.setMatte(
          matte: BridgeMatte(
              layer: source.internallayerId, luma: false, inverted: false));
      p.uiState.model.refresh();
      await mount(tester, p);

      Rect at(String key) => tester.getRect(find.byKey(ValueKey<String>(key)));

      for (final (what, id) in [
        ('the row with the matte', gated.internallayerId),
        ('the row without one', source.internallayerId),
      ]) {
        expect(at('tl-matte-$id').width, closeTo(matteFaceWidth, 1.0),
            reason: 'the face is still the drawing\'s 84 on $what');
        expect(at('tl-blend-$id').left - at('tl-matte-$id').right,
            closeTo(outlineGap + matteToggleWidth, 1.0),
            reason: 'and the toggles\' room stands before the blend on $what, '
                'so the two rows keep the same columns');
      }

      final id = gated.internallayerId;
      expect(at('tl-matte-luma-$id').left,
          greaterThanOrEqualTo(at('tl-matte-$id').right - 0.5),
          reason: 'the luma toggle starts where the face ends');
      expect(at('tl-matte-invert-$id').right,
          lessThanOrEqualTo(at('tl-blend-$id').left + 0.5),
          reason: 'and the invert toggle ends before the blend picker');
    });

    testWidgets('the matte and the blend are one gap apart with no matte set',
        (tester) async {
      final p = withComp();
      final layer = p.comp.addSolidLayer();
      p.uiState.model.refresh();
      await mount(tester, p);
      final id = layer.internallayerId;

      Rect at(String key) =>
          tester.getRect(find.byKey(ValueKey<String>('tl-$key-$id')));

      expect(at('blend').left - at('matte').right, closeTo(outlineGap, 0.5),
          reason: 'and the matte face is one gap from the blend on a comp with '
              'no matte set — the toggles\' room appears with the first matte '
              'and not before');
    });

    /// 10d-sexies. **The mark is painted as one contour, with no edge down its
    /// own centre** (§5 of docs/impl/timeline-interaction.md). The halves are
    /// still the geometry oracle; what the canvas gets is their union,
    /// because two anti-aliased paths meeting on the centre line let the
    /// ground through between them and drew a seam down every key.
    test('a key mark is one contour and never an edge on the centre line', () {
      const x = 100.0, mid = 10.0, half = laneKeyHalf;

      for (final into in KeyShape.values) {
        for (final out in KeyShape.values) {
          final pair = (into, out);
          final path = keyMarkPath(pair, x, mid, half);
          final contours = path.computeMetrics().toList();

          // One contour per mark. The hourglass/hourglass pair is the note's
          // one exception: two triangles that meet at a point, and a point
          // two subpaths share draws no seam.
          expect(contours.length,
              into == out && into == KeyShape.hourglass ? 2 : 1,
              reason: '$pair is painted in one path with no interior edge');

          for (final contour in contours) {
            for (var d = 0.0; d < contour.length; d += 0.05) {
              final t = contour.getTangentForOffset(d)!;
              if ((t.position.dx - x).abs() > 0.01) continue;
              expect(t.vector.dx.abs(), greaterThan(0.01),
                  reason: '$pair draws an interior edge down the centre line '
                      'at ${t.position}');
            }
          }

          final left = keyHalfPath(into, x, mid, half, left: true);
          final right = keyHalfPath(out, x, mid, half, left: false);
          expect(path.getBounds(),
              left.getBounds().expandToInclude(right.getBounds()),
              reason: '$pair covers exactly what its two halves cover');
          for (final side in [true, false]) {
            final shape = side ? into : out;
            final w = (side ? -1.0 : 1.0) *
                (shape == KeyShape.diamond ? half : half * 8 / 11);
            final oracle = side ? left : right;
            for (final probe in [
              Offset(x + w * 0.4, mid - half * 0.5),
              Offset(x + w * 0.4, mid + half * 0.5),
              Offset(x + w * 0.9, mid),
              Offset(x + w * 0.9, mid - half * 0.9),
              Offset(x + w * 0.1, mid),
            ]) {
              expect(path.contains(probe), oracle.contains(probe),
                  reason: '$pair at $probe disagrees with its own '
                      '${side ? 'left' : 'right'} half');
            }
          }
        }
      }
    });

    /// 10e. **A fold-out row follows the density like every other row.**
    /// Measured under Compact, because a row that derived its own height
    /// would drift here first, and against the ruler opposite it, because the
    /// two halves are one table.
    testWidgets('a property row follows the density like every other row',
        (tester) async {
      final p = withComp();
      final layer = p.comp.addSolidLayer();
      layer.setTransform(
        prop: BridgeTransformProp.opacity,
        value: BridgeScalar.keyframed([
          for (final f in [0, 60])
            BridgeKeyframe(
              time: p.comp.timeOfFrame(frame: f),
              value: f.toDouble(),
              interpIn: const BridgeSideInterp.linear(),
              interpOut: const BridgeSideInterp.linear(),
            ),
        ]),
      );
      p.uiState.model.refresh();
      await mount(tester, p, density: DensityTokens.compact);
      const d = DensityTokens.compact;

      await openFold(tester, layer.internallayerId, group: 'Transform');
      await tester.pumpAndSettle();

      final ruler = tester.getRect(find.byKey(const ValueKey('tl-ruler')));
      final row =
          tester.getRect(find.byKey(ValueKey<String>('tl-row-${idOf(layer)}')));
      final prop = tester.getRect(find.byKey(
          ValueKey<String>('tl-keys-prop-${idOf(layer)}/transform/opacity')));
      final lane =
          tester.getRect(find.byKey(ValueKey<String>('tl-bar-${idOf(layer)}')));

      expect(row.height, closeTo(d.laneRow, 0.5));
      expect(prop.height, closeTo(d.laneRow, 0.5));
      expect(row.top - ruler.top, closeTo(d.ruler, 0.5),
          reason: 'the timecode row and the column header stand above the '
              'first layer, exactly the ruler opposite them');
      expect(lane.top, closeTo(row.top, 0.5),
          reason: 'the two halves are level in Compact too');
    });

    testWidgets('a narrowed switch column sheds its marks in order',
        (tester) async {
      final p = withComp();
      final layer = p.comp.addSolidLayer();
      layer.addEffect(name: 'blur');
      p.uiState.model.refresh();
      await mount(tester, p);
      final id = layer.internallayerId;

      expect(switchesGroupWidth, 6 * switchCellWidth);
      expect(renderGroupWidth, 6 * switchCellWidth);

      bool drawn(String name) =>
          find.byKey(ValueKey<String>('tl-$name-$id')).evaluate().isNotEmpty;

      final seam = find.byKey(const ValueKey('tl-seam-switches'));
      expect(find.descendant(of: seam, matching: find.byType(GestureDetector)),
          findsOneWidget,
          reason: 'the seam is a handle now, not only a rule');

      expect(drawn('guide'), isFalse);
      expect(drawn('shy'), isFalse);
      expect(drawn('locked'), isTrue);
      expect(drawn('solo'), isTrue);
      await tester.drag(seam, const Offset(400, 0));
      await tester.pump();
      expect(drawn('guide'), isTrue);
      expect(drawn('shy'), isTrue);

      await tester.drag(seam, const Offset(-2 * switchCellWidth, 0));
      await tester.pump();
      expect(drawn('guide'), isFalse, reason: 'the grid mark goes first');
      expect(drawn('shy'), isFalse, reason: 'then shy');
      expect(drawn('locked'), isTrue, reason: 'the padlock is still there');
      expect(drawn('visible'), isTrue,
          reason: 'and the eye is never in the ladder');

      await tester.drag(seam, const Offset(-200, 0));
      await tester.pump();
      expect(drawn('locked'), isFalse);
      expect(drawn('solo'), isFalse);
      expect(drawn('visible'), isTrue,
          reason: 'a column that cannot blind a layer is not worth keeping');

      await tester.drag(seam, const Offset(400, 0));
      await tester.pump();
      expect(drawn('guide'), isTrue, reason: 'the whole set comes back');

      final modes = find.byKey(const ValueKey('tl-seam-render'));
      expect(drawn('adjust'), isFalse, reason: 'put away to begin with');
      expect(drawn('mb'), isTrue);
      await tester.drag(modes, const Offset(switchCellWidth, 0));
      await tester.pump();
      expect(drawn('adjust'), isTrue, reason: 'adjustment is the first back');
      await tester.drag(modes, const Offset(-200, 0));
      await tester.pump();
      expect(drawn('adjust'), isFalse);
      expect(drawn('mb'), isTrue, reason: 'the first three are the floor');
      expect(drawn('fx'), isTrue, reason: 'fx leads the column and stays');
      expect(drawn('3d'), isTrue);
    });

    testWidgets('the Layers column updates the rows live during a drag',
        (tester) async {
      final p = withComp();
      final layer = p.comp.addSolidLayer();
      p.uiState.model.refresh();
      await mount(tester, p);
      final id = layer.internallayerId;

      double nameWidth() =>
          tester.getSize(find.byKey(ValueKey<String>('tl-name-$id'))).width;
      final before = nameWidth();

      final gesture = await tester.startGesture(
          tester.getCenter(find.byKey(const ValueKey('tl-seam-identity'))));
      await gesture.moveBy(const Offset(60, 0));
      await tester.pump();
      expect(nameWidth(), closeTo(before + 60, 1),
          reason: 'the row follows the hand');

      await gesture.up();
      await tester.pump();
      expect(nameWidth(), closeTo(before + 60, 1));
    });

    testWidgets('the motion blur master sits in the bottom bar',
        (tester) async {
      final p = withComp();
      p.comp.addSolidLayer();
      p.uiState.model.refresh();
      await mount(tester, p);

      expect(find.byKey(const ValueKey('tl-mb-master')), findsOneWidget);
    });

    /// 11. **Resizing the panel keeps the two halves one table** (owner,
    /// 2026-08-31: "adjust the timeline height made the divider lines between
    /// the outline and lane area not match up"). A height drag is a run of
    /// relayouts with the table scrolled somewhere; every one of them clamps
    /// both scroll positions, and any step that leaves the two offsets apart
    /// leaves every row seam apart until the next scroll.
    testWidgets('a panel-height change keeps the two halves level',
        (tester) async {
      final p = withComp();
      final layers = [
        for (var i = 0; i < 20; i++) p.comp.addSolidLayer(),
      ];
      p.uiState.model.refresh();
      await mount(tester, p, height: 300);

      final laneAt = laneBar(tester, layers.last).center;
      for (var i = 0; i < 4; i++) {
        await wheel(tester, laneAt, 120);
      }

      void levelWherever(String why) {
        var seen = 0;
        for (final l in layers) {
          final row = find.byKey(ValueKey<String>('tl-row-${idOf(l)}'));
          final bar = find.byKey(ValueKey<String>('tl-bar-${idOf(l)}'));
          if (row.evaluate().isEmpty || bar.evaluate().isEmpty) continue;
          seen++;
          expect(tester.getRect(bar).top, closeTo(tester.getRect(row).top, 0.5),
              reason: 'layer ${idOf(l)} came apart $why');
        }
        expect(seen, greaterThan(0), reason: 'some rows are on screen $why');
      }

      for (final h in [340.0, 260.0, 421.5, 287.3, 300.0]) {
        await mount(tester, p, height: h);
        await tester.pump();
        levelWherever('after a resize to $h');
      }

      final probe =
          layers.firstWhere((l) => find
              .byKey(ValueKey<String>('tl-row-${idOf(l)}'))
              .evaluate()
              .isNotEmpty);
      await wheel(tester, laneBar(tester, probe).center, -120);
      levelWherever('after scrolling again');
    });

    testWidgets('a trip to the graph and back keeps the rows where they were',
        (tester) async {
      final p = withComp();
      final layers = [
        for (var i = 0; i < 20; i++) p.comp.addSolidLayer(),
      ];
      p.uiState.model.refresh();
      await mount(tester, p, height: 300);

      final laneAt = laneBar(tester, layers.last).center;
      for (var i = 0; i < 3; i++) {
        await wheel(tester, laneAt, 120);
      }
      final probe = layers.firstWhere((l) =>
          find
              .byKey(ValueKey<String>('tl-row-${idOf(l)}'))
              .evaluate()
              .isNotEmpty &&
          outlineRow(tester, l).top > 100);
      final row = find.byKey(ValueKey<String>('tl-row-${idOf(probe)}'));
      final before = tester.getRect(row).top;

      await tester.tap(find.byKey(const ValueKey('tl-graph')));
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const ValueKey('tl-view-lanes')));
      await tester.pumpAndSettle();

      expect(tester.getRect(row).top, closeTo(before, 0.5),
          reason: 'the outline stays where it was left');
      final bar = find.byKey(ValueKey<String>('tl-bar-${idOf(probe)}'));
      expect(tester.getRect(bar).top, closeTo(before, 0.5),
          reason: 'and the lanes come back level with it');
    });

    /// The same table under each shape: every chrome row at the shape's own
    /// density, the cache bar on the ruler's floor at its own height, and a
    /// marker standing on it. This group reads the tokens, so a shape that
    /// moves a number cannot move a row away from its bar.
    for (final shape in ThemeShape.values) {
      testWidgets('the chrome rows stand at the density under $shape',
          (tester) async {
        final p = withComp();
        final layer = p.comp.addAdjustmentLayer();
        addMarkerFrb(p.comp, frame: 40, label: 'Chorus');
        p.uiState.model.refresh();
        final d = DensityTokens.forShape(shape, false);
        await mount(tester, p, density: d, shape: shape);

        final ruler = tester.getRect(find.byKey(const ValueKey('tl-ruler')));
        final cache = tester.getRect(find.byType(TimelineCacheBar).first);
        expect(ruler.height, closeTo(d.ruler, 0.5),
            reason: 'the ruler band is the two chrome rows');
        expect(cache.height, closeTo(d.cacheBar, 0.5),
            reason: 'the cache bar is the density\'s');
        expect(cache.bottom, closeTo(ruler.bottom, 0.5),
            reason: 'and it sits on the ruler floor');
        final flag = tester.getRect(find.byKey(
            ValueKey<String>('tl-marker-${markersOf(p.comp).single.id}')));
        expect(flag.bottom, closeTo(cache.top, 0.5),
            reason: 'the marker stands on the cache bar');

        final strip =
            tester.getRect(find.byKey(const ValueKey('tl-navigator')));
        final toolbar =
            tester.getRect(find.byKey(const ValueKey('tl-toolbar')));
        expect(strip.height, closeTo(DensityTokens.navigatorBand - 1, 0.5),
            reason: 'the navigator stands in its band, over its hairline');
        expect(toolbar.height,
            closeTo(d.timelineChromeRow + DensityTokens.navigatorBand, 0.5),
            reason: 'the toolbar row fills the band beside it');
        expect(ruler.top - strip.top, closeTo(DensityTokens.navigatorBand, 0.5));
        expect(outlineRow(tester, layer).top - ruler.top,
            closeTo(d.ruler, 0.5),
            reason: 'the first row starts under the ruler');
        expect(outlineRow(tester, layer).height, closeTo(d.laneRow, 0.5));
        expect(laneBar(tester, layer).height, closeTo(d.laneRow, 0.5));
        expect(tester.getRect(find.byType(CompTabsFrb)).height,
            closeTo(
                shape == ThemeShape.lantern ? lanternTimelineLine : d.headerStrip,
                0.5),
            reason: 'the panel header strip is the density\'s, or Lantern\'s '
                'own 28 line');
        expect(
            tester
                .getRect(find.byKey(const ValueKey('tl-lane-bottom-bar')))
                .height,
            closeTo(d.secondaryRow, 0.5));
      });
    }
  });
}

/// The Sequence view takes the layer's own bar row as the top of its clip
/// strip, so the outline's spacer holds everything *below* that row — one row
/// less than the view is tall. That row is the table's, and so the
/// density's, not one of the view's own.
final double _seqOwnRow = DensityTokens.regular.laneRow;
