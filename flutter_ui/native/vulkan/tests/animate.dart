import 'dart:ui';

void main() {
  final dispatcher = PlatformDispatcher.instance;
  var frame = 0;
  dispatcher.onBeginFrame = (_) {
    final recorder = PictureRecorder();
    Canvas(recorder).drawColor(const Color(0xFF276BAD), BlendMode.src);
    final picture = recorder.endRecording();
    if (frame % 4 == 0) {
      picture.toImageSync(1920 + frame, 1080).dispose();
    }
    frame++;
    final scene = (SceneBuilder()..addPicture(Offset.zero, picture)).build();
    dispatcher.views.first.render(scene);
    dispatcher.scheduleFrame(); scene.dispose();
    picture.dispose();
  };
  dispatcher.scheduleFrame();
}
