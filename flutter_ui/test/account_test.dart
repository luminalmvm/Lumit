import 'dart:convert';
import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/state/account.dart';
import 'package:lumit_flutter/state/secret_store.dart';

class _Local implements HttpClient {
  final HttpClient real;
  final int port;
  _Local(this.real, this.port);

  @override
  Future<HttpClientRequest> openUrl(String method, Uri url) => real.openUrl(
      method, Uri.parse('http://127.0.0.1:$port${url.path}'));

  @override
  void close({bool force = false}) => real.close(force: force);

  @override
  dynamic noSuchMethod(Invocation invocation) =>
      invocation.isSetter ? null : super.noSuchMethod(invocation);
}

void main() {
  test('signing out after a long wait gets a fresh token first', () async {
    secretStoreOverride = {'slot': 'r0'};
    final server = await HttpServer.bind(InternetAddress.loopbackIPv4, 0);
    addTearDown(() {
      secretStoreOverride = null;
      return server.close(force: true);
    });
    var fresh = 0;
    final out = <String?>[];
    server.listen((request) async {
      await request.drain<void>();
      final Object answer;
      if (request.uri.path == '/v1/auth/refresh') {
        fresh++;
        answer = {
          'refresh': 'r$fresh',
          'access': 'a$fresh',
          'access_expires': 0,
        };
      } else {
        if (request.uri.path == '/v1/auth/signout') {
          out.add(request.headers.value('authorization'));
        }
        answer = {'id': '1', 'email': 'ana@example.com', 'name': 'Ana'};
      }
      request.response.write(jsonEncode(answer));
      await request.response.close();
    });
    final real = HttpClient();
    await HttpOverrides.runZoned(() async {
      final account = AccountState();
      await account.use('slot');
      expect(account.signedIn, isTrue);
      final before = fresh;
      await account.signOut();
      expect(fresh, greaterThan(before));
      expect(out, ['Bearer a$fresh']);
      expect(account.signedIn, isFalse);
      expect(secretStoreOverride, isEmpty);
      account.dispose();
    }, createHttpClient: (_) => _Local(real, server.port));
  });
}
