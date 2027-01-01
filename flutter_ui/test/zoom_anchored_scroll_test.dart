
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/widgets/zoom_anchored_scroll.dart';

void main() {
  group('The anchored scroll', () {
    Future<void> show(
      WidgetTester tester,
      ZoomAnchoredScrollController controller,
      double width,
    ) async {
      await tester.pumpWidget(Directionality(
        textDirection: TextDirection.ltr,
        child: Align(
          alignment: Alignment.topLeft,
          child: SizedBox(
            width: 200,
            height: 50,
            child: SingleChildScrollView(
              scrollDirection: Axis.horizontal,
              controller: controller,
              child: SizedBox(width: width, height: 50),
            ),
          ),
        ),
      ));
    }

    testWidgets('holds the anchored frame where it was, as the content grows',
        (tester) async {
      final controller = ZoomAnchoredScrollController();
      addTearDown(controller.dispose);
      await show(tester, controller, 1000);
      controller.jumpTo(460);
      await tester.pump();
      expect(controller.offset, 460);

      controller.hold(
          const ZoomAnchor(frame: 50, viewportX: 40, frames: 100));
      await show(tester, controller, 2000);
      expect(controller.offset, closeTo(960, 0.01),
          reason: 'frame 50 is at x=1000 now, and 1000 - 960 is still x=40');
    });

    testWidgets('a large zoom out stays anchored after scroll physics settles',
        (tester) async {
      final controller = ZoomAnchoredScrollController();
      addTearDown(controller.dispose);
      await show(tester, controller, 4024);
      controller.jumpTo(1812);
      await tester.pumpAndSettle();
      controller.hold(const ZoomAnchor(frame: 50, viewportX: 100, frames: 100));
      await show(tester, controller, 400.2);
      expect(controller.offset, closeTo(100.1, 0.01));
      await tester.pumpAndSettle();
      expect(controller.offset, closeTo(100.1, 0.01));
    });

    /// One-shot on purpose: an anchor that outlived the zoom would be applied
    /// by the next unrelated layout — a window resize — and drag the view back
    /// to a zoom the reader had since scrolled away from.
    testWidgets('an anchor is spent by the layout that applies it',
        (tester) async {
      final controller = ZoomAnchoredScrollController();
      addTearDown(controller.dispose);
      await show(tester, controller, 1000);
      controller.hold(const ZoomAnchor(frame: 50, viewportX: 40, frames: 100));
      await show(tester, controller, 2000);
      expect(controller.anchor, isNull, reason: 'the zoom spent it');

      controller.jumpTo(100);
      await show(tester, controller, 1600);
      await show(tester, controller, 1600);
      expect(controller.offset, 100,
          reason: 'a spent anchor cannot pull the view back to the zoom');
    });
  });
}
