// GENERATED CODE - DO NOT MODIFY BY HAND
// coverage:ignore-file
// ignore_for_file: type=lint
// ignore_for_file: unused_element, deprecated_member_use, deprecated_member_use_from_same_package, use_function_type_syntax_for_parameters, unnecessary_const, avoid_init_to_null, invalid_override_different_default_values_named, prefer_expression_function_bodies, annotate_overrides, invalid_annotation_target, unnecessary_question_mark

part of 'plugin_questions.dart';

// **************************************************************************
// FreezedGenerator
// **************************************************************************

// dart format off
T _$identity<T>(T value) => value;

/// @nodoc
mixin _$BridgePluginAsk {
  int get id;

  /// Create a copy of BridgePluginAsk
  /// with the given fields replaced by the non-null parameter values.
  @JsonKey(includeFromJson: false, includeToJson: false)
  @pragma('vm:prefer-inline')
  $BridgePluginAskCopyWith<BridgePluginAsk> get copyWith =>
      _$BridgePluginAskCopyWithImpl<BridgePluginAsk>(
          this as BridgePluginAsk, _$identity);

  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        (other.runtimeType == runtimeType &&
            other is BridgePluginAsk &&
            (identical(other.id, id) || other.id == id));
  }

  @override
  int get hashCode => Object.hash(runtimeType, id);

  @override
  String toString() {
    return 'BridgePluginAsk(id: $id)';
  }
}

/// @nodoc
abstract mixin class $BridgePluginAskCopyWith<$Res> {
  factory $BridgePluginAskCopyWith(
          BridgePluginAsk value, $Res Function(BridgePluginAsk) _then) =
      _$BridgePluginAskCopyWithImpl;
  @useResult
  $Res call({int id});
}

/// @nodoc
class _$BridgePluginAskCopyWithImpl<$Res>
    implements $BridgePluginAskCopyWith<$Res> {
  _$BridgePluginAskCopyWithImpl(this._self, this._then);

  final BridgePluginAsk _self;
  final $Res Function(BridgePluginAsk) _then;

  /// Create a copy of BridgePluginAsk
  /// with the given fields replaced by the non-null parameter values.
  @pragma('vm:prefer-inline')
  @override
  $Res call({
    Object? id = null,
  }) {
    return _then(_self.copyWith(
      id: null == id
          ? _self.id
          : id // ignore: cast_nullable_to_non_nullable
              as int,
    ));
  }
}

/// Adds pattern-matching-related methods to [BridgePluginAsk].
extension BridgePluginAskPatterns on BridgePluginAsk {
  /// A variant of `map` that fallback to returning `orElse`.
  ///
  /// It is equivalent to doing:
  /// ```dart
  /// switch (sealedClass) {
  ///   case final Subclass value:
  ///     return ...;
  ///   case _:
  ///     return orElse();
  /// }
  /// ```

  @optionalTypeArgs
  TResult maybeMap<TResult extends Object?>({
    TResult Function(BridgePluginAsk_Question value)? question,
    TResult Function(BridgePluginAsk_Withdrawn value)? withdrawn,
    required TResult orElse(),
  }) {
    final _that = this;
    switch (_that) {
      case BridgePluginAsk_Question() when question != null:
        return question(_that);
      case BridgePluginAsk_Withdrawn() when withdrawn != null:
        return withdrawn(_that);
      case _:
        return orElse();
    }
  }

  /// A `switch`-like method, using callbacks.
  ///
  /// Callbacks receives the raw object, upcasted.
  /// It is equivalent to doing:
  /// ```dart
  /// switch (sealedClass) {
  ///   case final Subclass value:
  ///     return ...;
  ///   case final Subclass2 value:
  ///     return ...;
  /// }
  /// ```

  @optionalTypeArgs
  TResult map<TResult extends Object?>({
    required TResult Function(BridgePluginAsk_Question value) question,
    required TResult Function(BridgePluginAsk_Withdrawn value) withdrawn,
  }) {
    final _that = this;
    switch (_that) {
      case BridgePluginAsk_Question():
        return question(_that);
      case BridgePluginAsk_Withdrawn():
        return withdrawn(_that);
    }
  }

  /// A variant of `map` that fallback to returning `null`.
  ///
  /// It is equivalent to doing:
  /// ```dart
  /// switch (sealedClass) {
  ///   case final Subclass value:
  ///     return ...;
  ///   case _:
  ///     return null;
  /// }
  /// ```

  @optionalTypeArgs
  TResult? mapOrNull<TResult extends Object?>({
    TResult? Function(BridgePluginAsk_Question value)? question,
    TResult? Function(BridgePluginAsk_Withdrawn value)? withdrawn,
  }) {
    final _that = this;
    switch (_that) {
      case BridgePluginAsk_Question() when question != null:
        return question(_that);
      case BridgePluginAsk_Withdrawn() when withdrawn != null:
        return withdrawn(_that);
      case _:
        return null;
    }
  }

  /// A variant of `when` that fallback to an `orElse` callback.
  ///
  /// It is equivalent to doing:
  /// ```dart
  /// switch (sealedClass) {
  ///   case Subclass(:final field):
  ///     return ...;
  ///   case _:
  ///     return orElse();
  /// }
  /// ```

  @optionalTypeArgs
  TResult maybeWhen<TResult extends Object?>({
    TResult Function(int id, String plugin, String text)? question,
    TResult Function(int id)? withdrawn,
    required TResult orElse(),
  }) {
    final _that = this;
    switch (_that) {
      case BridgePluginAsk_Question() when question != null:
        return question(_that.id, _that.plugin, _that.text);
      case BridgePluginAsk_Withdrawn() when withdrawn != null:
        return withdrawn(_that.id);
      case _:
        return orElse();
    }
  }

  /// A `switch`-like method, using callbacks.
  ///
  /// As opposed to `map`, this offers destructuring.
  /// It is equivalent to doing:
  /// ```dart
  /// switch (sealedClass) {
  ///   case Subclass(:final field):
  ///     return ...;
  ///   case Subclass2(:final field2):
  ///     return ...;
  /// }
  /// ```

  @optionalTypeArgs
  TResult when<TResult extends Object?>({
    required TResult Function(int id, String plugin, String text) question,
    required TResult Function(int id) withdrawn,
  }) {
    final _that = this;
    switch (_that) {
      case BridgePluginAsk_Question():
        return question(_that.id, _that.plugin, _that.text);
      case BridgePluginAsk_Withdrawn():
        return withdrawn(_that.id);
    }
  }

  /// A variant of `when` that fallback to returning `null`
  ///
  /// It is equivalent to doing:
  /// ```dart
  /// switch (sealedClass) {
  ///   case Subclass(:final field):
  ///     return ...;
  ///   case _:
  ///     return null;
  /// }
  /// ```

  @optionalTypeArgs
  TResult? whenOrNull<TResult extends Object?>({
    TResult? Function(int id, String plugin, String text)? question,
    TResult? Function(int id)? withdrawn,
  }) {
    final _that = this;
    switch (_that) {
      case BridgePluginAsk_Question() when question != null:
        return question(_that.id, _that.plugin, _that.text);
      case BridgePluginAsk_Withdrawn() when withdrawn != null:
        return withdrawn(_that.id);
      case _:
        return null;
    }
  }
}

/// @nodoc

class BridgePluginAsk_Question extends BridgePluginAsk {
  const BridgePluginAsk_Question(
      {required this.id, required this.plugin, required this.text})
      : super._();

  @override
  final int id;
  final String plugin;
  final String text;

  /// Create a copy of BridgePluginAsk
  /// with the given fields replaced by the non-null parameter values.
  @override
  @JsonKey(includeFromJson: false, includeToJson: false)
  @pragma('vm:prefer-inline')
  $BridgePluginAsk_QuestionCopyWith<BridgePluginAsk_Question> get copyWith =>
      _$BridgePluginAsk_QuestionCopyWithImpl<BridgePluginAsk_Question>(
          this, _$identity);

  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        (other.runtimeType == runtimeType &&
            other is BridgePluginAsk_Question &&
            (identical(other.id, id) || other.id == id) &&
            (identical(other.plugin, plugin) || other.plugin == plugin) &&
            (identical(other.text, text) || other.text == text));
  }

  @override
  int get hashCode => Object.hash(runtimeType, id, plugin, text);

  @override
  String toString() {
    return 'BridgePluginAsk.question(id: $id, plugin: $plugin, text: $text)';
  }
}

/// @nodoc
abstract mixin class $BridgePluginAsk_QuestionCopyWith<$Res>
    implements $BridgePluginAskCopyWith<$Res> {
  factory $BridgePluginAsk_QuestionCopyWith(BridgePluginAsk_Question value,
          $Res Function(BridgePluginAsk_Question) _then) =
      _$BridgePluginAsk_QuestionCopyWithImpl;
  @override
  @useResult
  $Res call({int id, String plugin, String text});
}

/// @nodoc
class _$BridgePluginAsk_QuestionCopyWithImpl<$Res>
    implements $BridgePluginAsk_QuestionCopyWith<$Res> {
  _$BridgePluginAsk_QuestionCopyWithImpl(this._self, this._then);

  final BridgePluginAsk_Question _self;
  final $Res Function(BridgePluginAsk_Question) _then;

  /// Create a copy of BridgePluginAsk
  /// with the given fields replaced by the non-null parameter values.
  @override
  @pragma('vm:prefer-inline')
  $Res call({
    Object? id = null,
    Object? plugin = null,
    Object? text = null,
  }) {
    return _then(BridgePluginAsk_Question(
      id: null == id
          ? _self.id
          : id // ignore: cast_nullable_to_non_nullable
              as int,
      plugin: null == plugin
          ? _self.plugin
          : plugin // ignore: cast_nullable_to_non_nullable
              as String,
      text: null == text
          ? _self.text
          : text // ignore: cast_nullable_to_non_nullable
              as String,
    ));
  }
}

/// @nodoc

class BridgePluginAsk_Withdrawn extends BridgePluginAsk {
  const BridgePluginAsk_Withdrawn({required this.id}) : super._();

  @override
  final int id;

  /// Create a copy of BridgePluginAsk
  /// with the given fields replaced by the non-null parameter values.
  @override
  @JsonKey(includeFromJson: false, includeToJson: false)
  @pragma('vm:prefer-inline')
  $BridgePluginAsk_WithdrawnCopyWith<BridgePluginAsk_Withdrawn> get copyWith =>
      _$BridgePluginAsk_WithdrawnCopyWithImpl<BridgePluginAsk_Withdrawn>(
          this, _$identity);

  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        (other.runtimeType == runtimeType &&
            other is BridgePluginAsk_Withdrawn &&
            (identical(other.id, id) || other.id == id));
  }

  @override
  int get hashCode => Object.hash(runtimeType, id);

  @override
  String toString() {
    return 'BridgePluginAsk.withdrawn(id: $id)';
  }
}

/// @nodoc
abstract mixin class $BridgePluginAsk_WithdrawnCopyWith<$Res>
    implements $BridgePluginAskCopyWith<$Res> {
  factory $BridgePluginAsk_WithdrawnCopyWith(BridgePluginAsk_Withdrawn value,
          $Res Function(BridgePluginAsk_Withdrawn) _then) =
      _$BridgePluginAsk_WithdrawnCopyWithImpl;
  @override
  @useResult
  $Res call({int id});
}

/// @nodoc
class _$BridgePluginAsk_WithdrawnCopyWithImpl<$Res>
    implements $BridgePluginAsk_WithdrawnCopyWith<$Res> {
  _$BridgePluginAsk_WithdrawnCopyWithImpl(this._self, this._then);

  final BridgePluginAsk_Withdrawn _self;
  final $Res Function(BridgePluginAsk_Withdrawn) _then;

  /// Create a copy of BridgePluginAsk
  /// with the given fields replaced by the non-null parameter values.
  @override
  @pragma('vm:prefer-inline')
  $Res call({
    Object? id = null,
  }) {
    return _then(BridgePluginAsk_Withdrawn(
      id: null == id
          ? _self.id
          : id // ignore: cast_nullable_to_non_nullable
              as int,
    ));
  }
}

// dart format on
