import 'dart:ui';

void main() {
  final dispatcher = PlatformDispatcher.instance;
  dispatcher.onBeginFrame = (_) {
    final recorder = PictureRecorder();
    Canvas(recorder).drawColor(const Color(0xFF276BAD), BlendMode.src);
    final picture = recorder.endRecording();
    final scene = (SceneBuilder()..addPicture(Offset.zero, picture)).build();
    dispatcher.views.first.render(scene);
    dispatcher.scheduleFrame(); scene.dispose();
    picture.dispose();
  };
  dispatcher.scheduleFrame();
}
