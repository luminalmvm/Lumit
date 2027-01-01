import 'dart:ffi' hide Size;
import 'dart:io' show exit;
import 'dart:ui' as ui;

import 'package:ffi/ffi.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/panels/viewer_texture_controller.dart';
import 'package:lumit_flutter/state/background.dart';

typedef _Ptr = Pointer<Void>;

int _surface() {
  final lib = DynamicLibrary.process();
  final send = lib.lookupFunction<_Ptr Function(_Ptr, _Ptr, _Ptr),
      _Ptr Function(_Ptr, _Ptr, _Ptr)>('objc_msgSend');
  _Ptr named(String lookup, String name) => lib.lookupFunction<
      _Ptr Function(Pointer<Utf8>),
      _Ptr Function(Pointer<Utf8>)>(lookup)(name.toNativeUtf8());
  final plist = send(
      named('objc_getClass', 'NSString'),
      named('sel_registerName', 'stringWithUTF8String:'),
      '<plist><dict>'
              '<key>IOSurfaceWidth</key><integer>256</integer>'
              '<key>IOSurfaceHeight</key><integer>256</integer>'
              '<key>IOSurfaceBytesPerElement</key><integer>4</integer>'
              '<key>IOSurfacePixelFormat</key><integer>1111970369</integer>'
              '</dict></plist>'
          .toNativeUtf8()
          .cast());
  final made = lib.lookupFunction<_Ptr Function(_Ptr), _Ptr Function(_Ptr)>(
          'IOSurfaceCreate')(
      send(plist, named('sel_registerName', 'propertyList'), nullptr));
  return lib.lookupFunction<Uint32 Function(_Ptr), int Function(_Ptr)>(
      'IOSurfaceGetID')(made);
}

Future<void> main() async {
  WidgetsFlutterBinding.ensureInitialized();
  final recorder = ui.PictureRecorder();
  Canvas(recorder).drawColor(const Color(0xff808080), BlendMode.src);
  final kept = recorder.endRecording().toImageSync(64, 64);
  final textures = [for (var i = 0; i < 1000; i++) ViewerTextureController()];
  final ids = [
    for (final texture in textures)
      (await texture.ensureRegistered(_surface(), 256, 256))!
  ];
  runApp(Directionality(
    textDirection: TextDirection.ltr,
    child: Wrap(children: [
      for (final id in ids.take(500))
        SizedBox.square(dimension: 8, child: Texture(textureId: id)),
      RawImage(image: kept),
      for (final id in ids.skip(500))
        SizedBox.square(dimension: 8, child: Texture(textureId: id)),
    ]),
  ));
  await showWindow();
  await Future<void>.delayed(const Duration(seconds: 1));
  await Future.wait([for (final texture in textures) texture.frameReady()]);
  if (textures.any((texture) => texture.debugDrawn == 0)) exit(1);
  await Future<void>.delayed(const Duration(seconds: 1));
  for (final texture in textures.skip(500)) {
    texture.frameReady();
  }
  await ServicesBinding.instance.exitApplication(ui.AppExitType.required);
}
