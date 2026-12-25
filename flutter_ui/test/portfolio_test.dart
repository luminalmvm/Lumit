import 'dart:async';

import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/shell/portfolio_in_place.dart' show portfolioFit;
import 'package:lumit_flutter/state/account.dart';
import 'package:lumit_flutter/state/portfolio.dart';

class _Unreachable extends AccountState {
  final sent = <String>[];

  _Unreachable() {
    account = const CloudAccount(id: 'a', email: 'a@lumit.test', name: 'A');
  }

  @override
  Future<Map<String, dynamic>> call(String method, String path,
      {Object? body,
      List<int>? bytes,
      String? contentType,
      Map<String, String>? headers}) async {
    sent.add('$method $path');
    throw const CloudError('offline');
  }
}

class _Slow extends AccountState {
  final answer = Completer<void>();
  final sent = <String>[];

  void become(String id) =>
      account = CloudAccount(id: id, email: '$id@lumit.test', name: id);

  _Slow() {
    become('a');
  }

  @override
  Future<Map<String, dynamic>> call(String method, String path,
      {Object? body,
      List<int>? bytes,
      String? contentType,
      Map<String, String>? headers}) async {
    final who = account!.id;
    sent.add('$who $method');
    if (method != 'GET') await answer.future;
    return {
      'page': {'rev': who == 'a' ? 9 : 1, 'name': who},
    };
  }
}

void main() {
  test('typing into a full field keeps what was already there', () {
    TextEditingValue fit(String text, int caret, int most, {int? lines}) {
      final field = TextEditingController.fromValue(TextEditingValue(
          text: text, selection: TextSelection.collapsed(offset: caret)));
      addTearDown(field.dispose);
      portfolioFit(field, most, newlines: true, lines: lines);
      return field.value;
    }

    final typed = fit('abXYcd', 4, 4);
    expect(typed.text, 'abcd');
    expect(typed.selection.baseOffset, 2);

    final entered = fit('1\n\n2\n3', 2, 100, lines: 3);
    expect(entered.text, '1\n2\n3');
    expect(entered.selection.baseOffset, 1);
  });

  test('edits still on their way stay with the account that made them',
      () async {
    final account = _Slow();
    final portfolio = PortfolioState(account);
    await portfolio.refresh();
    final first = portfolio.setSubdomain('one');
    final second = portfolio.setSubdomain('two');
    await Future<void>.delayed(Duration.zero);
    account.become('b');
    account.answer.complete();
    await first;
    await second;
    await Future<void>.delayed(Duration.zero);
    expect(account.sent.where((s) => s.startsWith('b') && s != 'b GET'),
        isEmpty);
    expect(portfolio.page?.name, 'b');
  });

  test('a page that could not be read is never sent whole', () async {
    final account = _Unreachable();
    final portfolio = PortfolioState(account);
    await portfolio.refresh();
    await portfolio.add('r_1');
    await portfolio.addHeading('Work');
    await portfolio.move(0, 1);
    expect(account.sent.where((s) => s.startsWith('PUT')), isEmpty);
    expect(portfolio.failure, isNotNull);
    expect(portfolio.items, isEmpty);
  });
}
