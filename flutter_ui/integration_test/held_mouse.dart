import 'dart:async';
import 'dart:convert';
import 'dart:io';
import 'dart:typed_data';

import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';

class _Mouse {
  static const _registry = 2, _listed = 3, _seat = 4, _maker = 5, _mouse = 6;
  final Socket _socket;
  final _clock = Stopwatch()..start();
  _Mouse(this._socket);

  static Future<_Mouse> plugIn() async {
    final env = Platform.environment;
    final mouse = _Mouse(await Socket.connect(
        InternetAddress('${env['XDG_RUNTIME_DIR']}/${env['WAYLAND_DISPLAY']}',
            type: InternetAddressType.unix),
        0));
    final listed = Completer<void>();
    final globals = <String, int>{};
    var unread = Uint8List(0);
    mouse._socket.listen((bytes) {
      unread = Uint8List.fromList([...unread, ...bytes]);
      while (unread.length >= 8) {
        final data = ByteData.sublistView(unread);
        final object = data.getUint32(0, Endian.host);
        final size = data.getUint32(4, Endian.host) >> 16;
        if (unread.length < size) break;
        if (object == _registry) {
          final length = data.getUint32(12, Endian.host);
          globals[ascii.decode(unread.sublist(16, 15 + length))] =
              data.getUint32(8, Endian.host);
        } else if (object == _listed) {
          listed.complete();
        }
        unread = unread.sublist(size);
      }
    });
    mouse
      .._send(1, 1, [_registry])
      .._send(1, 0, [_listed]);
    await listed.future;
    mouse
      .._bind(globals, 'wl_seat', _seat)
      .._bind(globals, 'zwlr_virtual_pointer_manager_v1', _maker)
      .._send(_maker, 0, [_seat, _mouse]);
    return mouse;
  }

  void _bind(Map<String, int> globals, String name, int id) {
    final text = Uint8List((name.length + 4) ~/ 4 * 4)
      ..setAll(0, ascii.encode(name));
    _send(_registry, 0, [
      globals[name]!,
      name.length + 1,
      ...Uint32List.sublistView(text),
      1,
      id,
    ]);
  }

  void _send(int object, int request, List<int> words) =>
      _socket.add(Uint8List.sublistView(Uint32List.fromList(
          [object, (words.length + 2) * 4 << 16 | request, ...words])));

  Future<void> move(int x, int y) async {
    _send(_mouse, 1, [_clock.elapsedMilliseconds, x, y, 1000, 1000]);
    await _wait(5);
    _send(_mouse, 4, []);
  }

  void hold() => this
    .._send(_mouse, 2, [_clock.elapsedMilliseconds, 0x110, 1])
    .._send(_mouse, 4, []);
}

Future<void> _sway(String command) async {
  final clock = Stopwatch()..start();
  while (true) {
    final result = await Process.run('swaymsg', [command]);
    if (result.exitCode == 0) return;
    if (clock.elapsed > const Duration(seconds: 10)) {
      stderr.writeln('$command: ${result.stdout}${result.stderr}');
      exit(1);
    }
    await _wait(100);
  }
}

Future<void> _wait(int milliseconds) =>
    Future<void>.delayed(Duration(milliseconds: milliseconds));

Future<void> main() async {
  Offset? held, last;
  var moves = 0;
  runApp(Listener(
    behavior: HitTestBehavior.opaque,
    onPointerDown: (event) => held = event.localPosition,
    onPointerMove: (event) {
      moves++;
      last = event.localPosition;
    },
    child: const ColoredBox(color: Color(0xff808080), child: SizedBox.expand()),
  ));
  await WidgetsBinding.instance.waitUntilFirstFrameRasterized;
  final mouse = await _Mouse.plugIn();
  await _sway('floating enable');
  await _wait(1000);
  await _sway('output HEADLESS-1 power off');
  await _wait(500);
  await const MethodChannel('lumit/window')
      .invokeMethod<bool>('backdrop', {'kind': 'none'});
  await _wait(500);
  await mouse.move(500, 500);
  await _wait(200);
  mouse.hold();
  await _wait(200);
  for (var i = 1; i <= 20; i++) {
    await mouse.move(500 + i * 5, 500);
    await _wait(15);
  }
  await _wait(300);
  final far = held == null || last == null ? 0 : last!.dx - held!.dx;
  stdout.writeln('held at $held, $moves moves, $far of 128 pixels');
  exit(moves >= 10 && (far - 128).abs() < 2 ? 0 : 1);
}
