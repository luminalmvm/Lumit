import 'dart:convert';

import 'package:lumit_flutter/src/rust/api/expressions.dart';

class ExpressionsMetadata {
  // Empty until [load] has run, rather than uninitialised: anything that offers
  // completions is built before the engine has answered, and an empty list is a
  // field with no suggestions yet, not a crash.
  static ExpressionsApi api = ExpressionsApi(functions: []);

  static Future<void> load() async {
    var data = await Expressions.getExpressionsMetadata();
    final parsed = jsonDecode(data);
    var a = ExpressionsApi.fromJson(parsed);
    final regExp = RegExp(
        r'[\^$*.\[\]{}()?\-"!@#%&/\,><:;_~`+='
        "'"
        ']');


    for(var f in a.functions) {
      if(f.name.startsWith("get\$")) {

        final type = f.params[0].type.replaceAll("&mut ", "");

        f.name = f.name.replaceAll("get\$", "$type.");
        f.signature = f.signature.replaceAll("get\$", "");
        f.isGetter = true;
      }
    }

    a.functions.removeWhere((i) => i.name.startsWith(regExp));

    api = a;
  }
}

class ExpressionsApi {
  final List<FunctionDef> functions;

  ExpressionsApi({
    required this.functions,
  });

  factory ExpressionsApi.fromJson(Map<String, dynamic> json) {
    return ExpressionsApi(
      functions: (json['functions'] as List<dynamic>)
          .map((i) => FunctionDef.fromJson(i))
          .toList(),
    );
  }
}

class FunctionDef {
  String name;
  List<Parameter> params;
  List<String> docComments;
  String signature;
  bool isGetter;

  FunctionDef({
    required this.name,
    required this.params,
    required this.docComments,
    required this.signature,
    this.isGetter = false,
  });

  factory FunctionDef.fromJson(Map<String, dynamic> json) {
    return FunctionDef(
      name: json['name'],
      params: json.containsKey("params")
          ? (json['params'] as List<dynamic>)
              .map((i) => Parameter.fromJson(i))
              .toList()
          : [],
      docComments: (json['docComments'] as List<dynamic>? ?? [])
          .map((i) => i.toString())
          .toList(),
      signature: (json['signature'] as String)
          .replaceAll(": Dynamic", "")
          .replaceAll("&mut ", ""),
    );
  }
}

class Parameter {
  final String type;

  Parameter({
    required this.type,
  });

  factory Parameter.fromJson(Map<String, dynamic> json) {
    return Parameter(
      type: json['type'] ?? "",
    );
  }
}
