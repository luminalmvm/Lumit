import 'dart:async';
import 'dart:convert';
import 'dart:typed_data';

import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/state/account.dart';
import 'package:lumit_flutter/state/friend_invites.dart';
import 'package:lumit_flutter/state/secret_store.dart';

class _Account extends AccountState {
  int checks = 0;
  bool offline = false;
  Completer<Map<String, dynamic>>? held;
  Map<String, dynamic> answer = const {'invites': <Object>[]};

  _Account() {
    account = const CloudAccount(id: 'a', email: 'a@lumit.test', name: 'A');
  }

  @override
  Future<Map<String, dynamic>> call(String method, String path,
      {Object? body,
      List<int>? bytes,
      String? contentType,
      Map<String, String>? headers}) async {
    if (method != 'GET') return const {};
    checks++;
    if (offline) throw const CloudError('offline');
    return held == null ? answer : await held!.future;
  }
}

void _checks(String what,
        Future<void> Function(WidgetTester, _Account, FriendInvites) body) =>
    testWidgets(what, (tester) async {
      secretStoreOverride = {'friend-key-a': '07' * 32};
      final account = _Account();
      final invites = FriendInvites(account)..start();
      await tester.pump();
      expect(account.checks, 1);
      await body(tester, account, invites);
      invites.dispose();
      secretStoreOverride = null;
    });

Future<void> _minutes(WidgetTester tester, int count) async {
  for (var i = 0; i < count; i++) {
    await tester.pump(const Duration(minutes: 1));
  }
}

void main() {
  _checks('invites are asked for every minute without the line, and six times '
      'an hour with it', (tester, account, invites) async {
    await _minutes(tester, 60);
    expect(account.checks, 61);
    invites.line = true;
    await _minutes(tester, 1);
    expect(account.checks, 62);
    await _minutes(tester, 60);
    expect(account.checks, 68);
    invites.line = false;
    await _minutes(tester, 3);
    expect(account.checks, 71);
  });

  _checks('a line that comes and goes asks once a minute at most',
      (tester, account, invites) async {
    for (var i = 0; i < 60; i++) {
      invites.line = i.isEven;
      await tester.pump(const Duration(seconds: 5));
    }
    expect(account.checks, 6);
  });

  _checks('a line that comes back after a while asks at once',
      (tester, account, invites) async {
    invites.line = true;
    await _minutes(tester, 4);
    expect(account.checks, 2);
    invites.line = false;
    invites.line = true;
    await tester.pump();
    expect(account.checks, 3);
  });

  _checks('a check that fails is tried again after a minute with the line up',
      (tester, account, invites) async {
    invites.line = true;
    account.offline = true;
    await _minutes(tester, 3);
    expect(account.checks, 4);
    account.offline = false;
    await _minutes(tester, 10);
    expect(account.checks, 5);
  });

  _checks('a check that never ends is given up after a minute',
      (tester, account, invites) async {
    account.held = Completer();
    unawaited(invites.check());
    await tester.pump();
    expect(account.checks, 2);
    account.held = null;
    await _minutes(tester, 3);
    expect(account.checks, greaterThan(3));
  });

  _checks('one check at a time, and a dismissed invite stays gone',
      (tester, account, invites) async {
    final keys = await inviteKeys(Uint8List.fromList(List.filled(32, 7)));
    const text = (link: 'l', password: null, project: 'Stack', look: false);
    account.answer = {
      'invites': [
        {
          'id': 'one',
          'sealed':
              await sealInvite(text, (await keys.extractPublicKey()).bytes),
        }
      ]
    };
    await invites.check();
    expect(invites.waiting.single.id, 'one');

    final held = account.held = Completer();
    final before = account.checks;
    unawaited(invites.check());
    unawaited(invites.check());
    final last = invites.check();
    await tester.pump();
    expect(account.checks, before + 1);
    await invites.dismiss('one');
    account.held = null;
    held.complete(account.answer);
    await last;
    expect(account.checks, before + 2);
    expect(invites.waiting, isEmpty);
  });

  test('an invite sealed to a computer opens with its key and no other', () async {
    final mine = await inviteKeys(Uint8List.fromList(List.filled(32, 7)));
    final other = await inviteKeys(Uint8List.fromList(List.filled(32, 9)));
    const text = (link: 'lumit://join/abc', password: 'open sesame', project: 'Stack', look: false);
    final sealed = await sealInvite(text, (await mine.extractPublicKey()).bytes);

    expect(sealed, matches(RegExp(r'^[\w-]+$')));
    expect(await openInvite(sealed, mine), text);
    expect(await openInvite(sealed, other), isNull);
    final spoilt = sealed.replaceRange(60, 61, sealed[60] == 'A' ? 'B' : 'A');
    expect(await openInvite(spoilt, mine), isNull);
    expect(await openInvite('not an invite', mine), isNull);
  });

  test('a job sealed for a computer opens there, and only as a job', () async {
    final mine = await inviteKeys(Uint8List.fromList(List.filled(32, 7)));
    final other = await inviteKeys(Uint8List.fromList(List.filled(32, 9)));
    final job = utf8.encode('{"job":"5b0c","spec":{"codec":"h264"}}');
    final sealed = await sealBox(job, (await mine.extractPublicKey()).bytes,
        info: 'lumit computer v1');

    expect(await openBox(sealed, mine, info: 'lumit computer v1'), job);
    expect(await openBox(sealed, other, info: 'lumit computer v1'), isNull);
    expect(await openInvite(sealed, mine), isNull);
  });
}
