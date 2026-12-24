// GENERATED CODE - DO NOT MODIFY BY HAND
// coverage:ignore-file
// ignore_for_file: type=lint
// ignore_for_file: unused_element, deprecated_member_use, deprecated_member_use_from_same_package, use_function_type_syntax_for_parameters, unnecessary_const, avoid_init_to_null, invalid_override_different_default_values_named, prefer_expression_function_bodies, annotate_overrides, invalid_annotation_target, unnecessary_question_mark

part of 'state.dart';

// **************************************************************************
// FreezedGenerator
// **************************************************************************

// dart format off
T _$identity<T>(T value) => value;

/// @nodoc
mixin _$BridgeOpened {
  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        (other.runtimeType == runtimeType && other is BridgeOpened);
  }

  @override
  int get hashCode => runtimeType.hashCode;

  @override
  String toString() {
    return 'BridgeOpened()';
  }
}

/// @nodoc
class $BridgeOpenedCopyWith<$Res> {
  $BridgeOpenedCopyWith(BridgeOpened _, $Res Function(BridgeOpened) __);
}

/// Adds pattern-matching-related methods to [BridgeOpened].
extension BridgeOpenedPatterns on BridgeOpened {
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
    TResult Function(BridgeOpened_Opened value)? opened,
    TResult Function(BridgeOpened_NotOpened value)? notOpened,
    TResult Function(BridgeOpened_TooNew value)? tooNew,
    TResult Function(BridgeOpened_OpenElsewhere value)? openElsewhere,
    required TResult orElse(),
  }) {
    final _that = this;
    switch (_that) {
      case BridgeOpened_Opened() when opened != null:
        return opened(_that);
      case BridgeOpened_NotOpened() when notOpened != null:
        return notOpened(_that);
      case BridgeOpened_TooNew() when tooNew != null:
        return tooNew(_that);
      case BridgeOpened_OpenElsewhere() when openElsewhere != null:
        return openElsewhere(_that);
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
    required TResult Function(BridgeOpened_Opened value) opened,
    required TResult Function(BridgeOpened_NotOpened value) notOpened,
    required TResult Function(BridgeOpened_TooNew value) tooNew,
    required TResult Function(BridgeOpened_OpenElsewhere value) openElsewhere,
  }) {
    final _that = this;
    switch (_that) {
      case BridgeOpened_Opened():
        return opened(_that);
      case BridgeOpened_NotOpened():
        return notOpened(_that);
      case BridgeOpened_TooNew():
        return tooNew(_that);
      case BridgeOpened_OpenElsewhere():
        return openElsewhere(_that);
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
    TResult? Function(BridgeOpened_Opened value)? opened,
    TResult? Function(BridgeOpened_NotOpened value)? notOpened,
    TResult? Function(BridgeOpened_TooNew value)? tooNew,
    TResult? Function(BridgeOpened_OpenElsewhere value)? openElsewhere,
  }) {
    final _that = this;
    switch (_that) {
      case BridgeOpened_Opened() when opened != null:
        return opened(_that);
      case BridgeOpened_NotOpened() when notOpened != null:
        return notOpened(_that);
      case BridgeOpened_TooNew() when tooNew != null:
        return tooNew(_that);
      case BridgeOpened_OpenElsewhere() when openElsewhere != null:
        return openElsewhere(_that);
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
    TResult Function(ProjectReference project, Uint32List converted)? opened,
    TResult Function()? notOpened,
    TResult Function()? tooNew,
    TResult Function(bool focused)? openElsewhere,
    required TResult orElse(),
  }) {
    final _that = this;
    switch (_that) {
      case BridgeOpened_Opened() when opened != null:
        return opened(_that.project, _that.converted);
      case BridgeOpened_NotOpened() when notOpened != null:
        return notOpened();
      case BridgeOpened_TooNew() when tooNew != null:
        return tooNew();
      case BridgeOpened_OpenElsewhere() when openElsewhere != null:
        return openElsewhere(_that.focused);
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
    required TResult Function(ProjectReference project, Uint32List converted)
        opened,
    required TResult Function() notOpened,
    required TResult Function() tooNew,
    required TResult Function(bool focused) openElsewhere,
  }) {
    final _that = this;
    switch (_that) {
      case BridgeOpened_Opened():
        return opened(_that.project, _that.converted);
      case BridgeOpened_NotOpened():
        return notOpened();
      case BridgeOpened_TooNew():
        return tooNew();
      case BridgeOpened_OpenElsewhere():
        return openElsewhere(_that.focused);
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
    TResult? Function(ProjectReference project, Uint32List converted)? opened,
    TResult? Function()? notOpened,
    TResult? Function()? tooNew,
    TResult? Function(bool focused)? openElsewhere,
  }) {
    final _that = this;
    switch (_that) {
      case BridgeOpened_Opened() when opened != null:
        return opened(_that.project, _that.converted);
      case BridgeOpened_NotOpened() when notOpened != null:
        return notOpened();
      case BridgeOpened_TooNew() when tooNew != null:
        return tooNew();
      case BridgeOpened_OpenElsewhere() when openElsewhere != null:
        return openElsewhere(_that.focused);
      case _:
        return null;
    }
  }
}

/// @nodoc

class BridgeOpened_Opened extends BridgeOpened {
  const BridgeOpened_Opened({required this.project, required this.converted})
      : super._();

  final ProjectReference project;
  final Uint32List converted;

  /// Create a copy of BridgeOpened
  /// with the given fields replaced by the non-null parameter values.
  @JsonKey(includeFromJson: false, includeToJson: false)
  @pragma('vm:prefer-inline')
  $BridgeOpened_OpenedCopyWith<BridgeOpened_Opened> get copyWith =>
      _$BridgeOpened_OpenedCopyWithImpl<BridgeOpened_Opened>(this, _$identity);

  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        (other.runtimeType == runtimeType &&
            other is BridgeOpened_Opened &&
            (identical(other.project, project) || other.project == project) &&
            const DeepCollectionEquality().equals(other.converted, converted));
  }

  @override
  int get hashCode => Object.hash(
      runtimeType, project, const DeepCollectionEquality().hash(converted));

  @override
  String toString() {
    return 'BridgeOpened.opened(project: $project, converted: $converted)';
  }
}

/// @nodoc
abstract mixin class $BridgeOpened_OpenedCopyWith<$Res>
    implements $BridgeOpenedCopyWith<$Res> {
  factory $BridgeOpened_OpenedCopyWith(
          BridgeOpened_Opened value, $Res Function(BridgeOpened_Opened) _then) =
      _$BridgeOpened_OpenedCopyWithImpl;
  @useResult
  $Res call({ProjectReference project, Uint32List converted});
}

/// @nodoc
class _$BridgeOpened_OpenedCopyWithImpl<$Res>
    implements $BridgeOpened_OpenedCopyWith<$Res> {
  _$BridgeOpened_OpenedCopyWithImpl(this._self, this._then);

  final BridgeOpened_Opened _self;
  final $Res Function(BridgeOpened_Opened) _then;

  /// Create a copy of BridgeOpened
  /// with the given fields replaced by the non-null parameter values.
  @pragma('vm:prefer-inline')
  $Res call({
    Object? project = null,
    Object? converted = null,
  }) {
    return _then(BridgeOpened_Opened(
      project: null == project
          ? _self.project
          : project // ignore: cast_nullable_to_non_nullable
              as ProjectReference,
      converted: null == converted
          ? _self.converted
          : converted // ignore: cast_nullable_to_non_nullable
              as Uint32List,
    ));
  }
}

/// @nodoc

class BridgeOpened_NotOpened extends BridgeOpened {
  const BridgeOpened_NotOpened() : super._();

  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        (other.runtimeType == runtimeType && other is BridgeOpened_NotOpened);
  }

  @override
  int get hashCode => runtimeType.hashCode;

  @override
  String toString() {
    return 'BridgeOpened.notOpened()';
  }
}

/// @nodoc

class BridgeOpened_TooNew extends BridgeOpened {
  const BridgeOpened_TooNew() : super._();

  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        (other.runtimeType == runtimeType && other is BridgeOpened_TooNew);
  }

  @override
  int get hashCode => runtimeType.hashCode;

  @override
  String toString() {
    return 'BridgeOpened.tooNew()';
  }
}

/// @nodoc

class BridgeOpened_OpenElsewhere extends BridgeOpened {
  const BridgeOpened_OpenElsewhere({required this.focused}) : super._();

  final bool focused;

  /// Create a copy of BridgeOpened
  /// with the given fields replaced by the non-null parameter values.
  @JsonKey(includeFromJson: false, includeToJson: false)
  @pragma('vm:prefer-inline')
  $BridgeOpened_OpenElsewhereCopyWith<BridgeOpened_OpenElsewhere>
      get copyWith =>
          _$BridgeOpened_OpenElsewhereCopyWithImpl<BridgeOpened_OpenElsewhere>(
              this, _$identity);

  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        (other.runtimeType == runtimeType &&
            other is BridgeOpened_OpenElsewhere &&
            (identical(other.focused, focused) || other.focused == focused));
  }

  @override
  int get hashCode => Object.hash(runtimeType, focused);

  @override
  String toString() {
    return 'BridgeOpened.openElsewhere(focused: $focused)';
  }
}

/// @nodoc
abstract mixin class $BridgeOpened_OpenElsewhereCopyWith<$Res>
    implements $BridgeOpenedCopyWith<$Res> {
  factory $BridgeOpened_OpenElsewhereCopyWith(BridgeOpened_OpenElsewhere value,
          $Res Function(BridgeOpened_OpenElsewhere) _then) =
      _$BridgeOpened_OpenElsewhereCopyWithImpl;
  @useResult
  $Res call({bool focused});
}

/// @nodoc
class _$BridgeOpened_OpenElsewhereCopyWithImpl<$Res>
    implements $BridgeOpened_OpenElsewhereCopyWith<$Res> {
  _$BridgeOpened_OpenElsewhereCopyWithImpl(this._self, this._then);

  final BridgeOpened_OpenElsewhere _self;
  final $Res Function(BridgeOpened_OpenElsewhere) _then;

  /// Create a copy of BridgeOpened
  /// with the given fields replaced by the non-null parameter values.
  @pragma('vm:prefer-inline')
  $Res call({
    Object? focused = null,
  }) {
    return _then(BridgeOpened_OpenElsewhere(
      focused: null == focused
          ? _self.focused
          : focused // ignore: cast_nullable_to_non_nullable
              as bool,
    ));
  }
}

/// @nodoc
mixin _$WorkerResponse {
  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        (other.runtimeType == runtimeType && other is WorkerResponse);
  }

  @override
  int get hashCode => runtimeType.hashCode;

  @override
  String toString() {
    return 'WorkerResponse()';
  }
}

/// @nodoc
class $WorkerResponseCopyWith<$Res> {
  $WorkerResponseCopyWith(WorkerResponse _, $Res Function(WorkerResponse) __);
}

/// Adds pattern-matching-related methods to [WorkerResponse].
extension WorkerResponsePatterns on WorkerResponse {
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
    TResult Function(WorkerResponse_RenderedDMABuf value)? renderedDmaBuf,
    TResult Function(WorkerResponse_RenderedSharedTexture value)?
        renderedSharedTexture,
    TResult Function(WorkerResponse_Scope value)? scope,
    TResult Function(WorkerResponse_Sampled value)? sampled,
    TResult Function(WorkerResponse_PlaybackEnded value)? playbackEnded,
    TResult Function(WorkerResponse_CacheFilled value)? cacheFilled,
    TResult Function(WorkerResponse_RenderProgress value)? renderProgress,
    TResult Function(WorkerResponse_FrameProfile value)? frameProfile,
    TResult Function(WorkerResponse_DeviceReset value)? deviceReset,
    TResult Function(WorkerResponse_NoGraphics value)? noGraphics,
    TResult Function(WorkerResponse_PlainStart value)? plainStart,
    TResult Function(WorkerResponse_FrameOverBudget value)? frameOverBudget,
    required TResult orElse(),
  }) {
    final _that = this;
    switch (_that) {
      case WorkerResponse_RenderedDMABuf() when renderedDmaBuf != null:
        return renderedDmaBuf(_that);
      case WorkerResponse_RenderedSharedTexture()
          when renderedSharedTexture != null:
        return renderedSharedTexture(_that);
      case WorkerResponse_Scope() when scope != null:
        return scope(_that);
      case WorkerResponse_Sampled() when sampled != null:
        return sampled(_that);
      case WorkerResponse_PlaybackEnded() when playbackEnded != null:
        return playbackEnded(_that);
      case WorkerResponse_CacheFilled() when cacheFilled != null:
        return cacheFilled(_that);
      case WorkerResponse_RenderProgress() when renderProgress != null:
        return renderProgress(_that);
      case WorkerResponse_FrameProfile() when frameProfile != null:
        return frameProfile(_that);
      case WorkerResponse_DeviceReset() when deviceReset != null:
        return deviceReset(_that);
      case WorkerResponse_NoGraphics() when noGraphics != null:
        return noGraphics(_that);
      case WorkerResponse_PlainStart() when plainStart != null:
        return plainStart(_that);
      case WorkerResponse_FrameOverBudget() when frameOverBudget != null:
        return frameOverBudget(_that);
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
    required TResult Function(WorkerResponse_RenderedDMABuf value)
        renderedDmaBuf,
    required TResult Function(WorkerResponse_RenderedSharedTexture value)
        renderedSharedTexture,
    required TResult Function(WorkerResponse_Scope value) scope,
    required TResult Function(WorkerResponse_Sampled value) sampled,
    required TResult Function(WorkerResponse_PlaybackEnded value) playbackEnded,
    required TResult Function(WorkerResponse_CacheFilled value) cacheFilled,
    required TResult Function(WorkerResponse_RenderProgress value)
        renderProgress,
    required TResult Function(WorkerResponse_FrameProfile value) frameProfile,
    required TResult Function(WorkerResponse_DeviceReset value) deviceReset,
    required TResult Function(WorkerResponse_NoGraphics value) noGraphics,
    required TResult Function(WorkerResponse_PlainStart value) plainStart,
    required TResult Function(WorkerResponse_FrameOverBudget value)
        frameOverBudget,
  }) {
    final _that = this;
    switch (_that) {
      case WorkerResponse_RenderedDMABuf():
        return renderedDmaBuf(_that);
      case WorkerResponse_RenderedSharedTexture():
        return renderedSharedTexture(_that);
      case WorkerResponse_Scope():
        return scope(_that);
      case WorkerResponse_Sampled():
        return sampled(_that);
      case WorkerResponse_PlaybackEnded():
        return playbackEnded(_that);
      case WorkerResponse_CacheFilled():
        return cacheFilled(_that);
      case WorkerResponse_RenderProgress():
        return renderProgress(_that);
      case WorkerResponse_FrameProfile():
        return frameProfile(_that);
      case WorkerResponse_DeviceReset():
        return deviceReset(_that);
      case WorkerResponse_NoGraphics():
        return noGraphics(_that);
      case WorkerResponse_PlainStart():
        return plainStart(_that);
      case WorkerResponse_FrameOverBudget():
        return frameOverBudget(_that);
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
    TResult? Function(WorkerResponse_RenderedDMABuf value)? renderedDmaBuf,
    TResult? Function(WorkerResponse_RenderedSharedTexture value)?
        renderedSharedTexture,
    TResult? Function(WorkerResponse_Scope value)? scope,
    TResult? Function(WorkerResponse_Sampled value)? sampled,
    TResult? Function(WorkerResponse_PlaybackEnded value)? playbackEnded,
    TResult? Function(WorkerResponse_CacheFilled value)? cacheFilled,
    TResult? Function(WorkerResponse_RenderProgress value)? renderProgress,
    TResult? Function(WorkerResponse_FrameProfile value)? frameProfile,
    TResult? Function(WorkerResponse_DeviceReset value)? deviceReset,
    TResult? Function(WorkerResponse_NoGraphics value)? noGraphics,
    TResult? Function(WorkerResponse_PlainStart value)? plainStart,
    TResult? Function(WorkerResponse_FrameOverBudget value)? frameOverBudget,
  }) {
    final _that = this;
    switch (_that) {
      case WorkerResponse_RenderedDMABuf() when renderedDmaBuf != null:
        return renderedDmaBuf(_that);
      case WorkerResponse_RenderedSharedTexture()
          when renderedSharedTexture != null:
        return renderedSharedTexture(_that);
      case WorkerResponse_Scope() when scope != null:
        return scope(_that);
      case WorkerResponse_Sampled() when sampled != null:
        return sampled(_that);
      case WorkerResponse_PlaybackEnded() when playbackEnded != null:
        return playbackEnded(_that);
      case WorkerResponse_CacheFilled() when cacheFilled != null:
        return cacheFilled(_that);
      case WorkerResponse_RenderProgress() when renderProgress != null:
        return renderProgress(_that);
      case WorkerResponse_FrameProfile() when frameProfile != null:
        return frameProfile(_that);
      case WorkerResponse_DeviceReset() when deviceReset != null:
        return deviceReset(_that);
      case WorkerResponse_NoGraphics() when noGraphics != null:
        return noGraphics(_that);
      case WorkerResponse_PlainStart() when plainStart != null:
        return plainStart(_that);
      case WorkerResponse_FrameOverBudget() when frameOverBudget != null:
        return frameOverBudget(_that);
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
    TResult Function(BridgeSharedFrameInfoLinux field0)? renderedDmaBuf,
    TResult Function(BridgeSharedFrameInfo field0)? renderedSharedTexture,
    TResult Function(BridgeScopeTrace field0)? scope,
    TResult Function(BridgeSampledPixels field0)? sampled,
    TResult Function()? playbackEnded,
    TResult Function()? cacheFilled,
    TResult Function(BridgeRenderProgress field0)? renderProgress,
    TResult Function(BridgeFrameProfile field0)? frameProfile,
    TResult Function()? deviceReset,
    TResult Function()? noGraphics,
    TResult Function(bool untilDriverChanges)? plainStart,
    TResult Function(BridgeFrameOverBudget field0)? frameOverBudget,
    required TResult orElse(),
  }) {
    final _that = this;
    switch (_that) {
      case WorkerResponse_RenderedDMABuf() when renderedDmaBuf != null:
        return renderedDmaBuf(_that.field0);
      case WorkerResponse_RenderedSharedTexture()
          when renderedSharedTexture != null:
        return renderedSharedTexture(_that.field0);
      case WorkerResponse_Scope() when scope != null:
        return scope(_that.field0);
      case WorkerResponse_Sampled() when sampled != null:
        return sampled(_that.field0);
      case WorkerResponse_PlaybackEnded() when playbackEnded != null:
        return playbackEnded();
      case WorkerResponse_CacheFilled() when cacheFilled != null:
        return cacheFilled();
      case WorkerResponse_RenderProgress() when renderProgress != null:
        return renderProgress(_that.field0);
      case WorkerResponse_FrameProfile() when frameProfile != null:
        return frameProfile(_that.field0);
      case WorkerResponse_DeviceReset() when deviceReset != null:
        return deviceReset();
      case WorkerResponse_NoGraphics() when noGraphics != null:
        return noGraphics();
      case WorkerResponse_PlainStart() when plainStart != null:
        return plainStart(_that.untilDriverChanges);
      case WorkerResponse_FrameOverBudget() when frameOverBudget != null:
        return frameOverBudget(_that.field0);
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
    required TResult Function(BridgeSharedFrameInfoLinux field0) renderedDmaBuf,
    required TResult Function(BridgeSharedFrameInfo field0)
        renderedSharedTexture,
    required TResult Function(BridgeScopeTrace field0) scope,
    required TResult Function(BridgeSampledPixels field0) sampled,
    required TResult Function() playbackEnded,
    required TResult Function() cacheFilled,
    required TResult Function(BridgeRenderProgress field0) renderProgress,
    required TResult Function(BridgeFrameProfile field0) frameProfile,
    required TResult Function() deviceReset,
    required TResult Function() noGraphics,
    required TResult Function(bool untilDriverChanges) plainStart,
    required TResult Function(BridgeFrameOverBudget field0) frameOverBudget,
  }) {
    final _that = this;
    switch (_that) {
      case WorkerResponse_RenderedDMABuf():
        return renderedDmaBuf(_that.field0);
      case WorkerResponse_RenderedSharedTexture():
        return renderedSharedTexture(_that.field0);
      case WorkerResponse_Scope():
        return scope(_that.field0);
      case WorkerResponse_Sampled():
        return sampled(_that.field0);
      case WorkerResponse_PlaybackEnded():
        return playbackEnded();
      case WorkerResponse_CacheFilled():
        return cacheFilled();
      case WorkerResponse_RenderProgress():
        return renderProgress(_that.field0);
      case WorkerResponse_FrameProfile():
        return frameProfile(_that.field0);
      case WorkerResponse_DeviceReset():
        return deviceReset();
      case WorkerResponse_NoGraphics():
        return noGraphics();
      case WorkerResponse_PlainStart():
        return plainStart(_that.untilDriverChanges);
      case WorkerResponse_FrameOverBudget():
        return frameOverBudget(_that.field0);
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
    TResult? Function(BridgeSharedFrameInfoLinux field0)? renderedDmaBuf,
    TResult? Function(BridgeSharedFrameInfo field0)? renderedSharedTexture,
    TResult? Function(BridgeScopeTrace field0)? scope,
    TResult? Function(BridgeSampledPixels field0)? sampled,
    TResult? Function()? playbackEnded,
    TResult? Function()? cacheFilled,
    TResult? Function(BridgeRenderProgress field0)? renderProgress,
    TResult? Function(BridgeFrameProfile field0)? frameProfile,
    TResult? Function()? deviceReset,
    TResult? Function()? noGraphics,
    TResult? Function(bool untilDriverChanges)? plainStart,
    TResult? Function(BridgeFrameOverBudget field0)? frameOverBudget,
  }) {
    final _that = this;
    switch (_that) {
      case WorkerResponse_RenderedDMABuf() when renderedDmaBuf != null:
        return renderedDmaBuf(_that.field0);
      case WorkerResponse_RenderedSharedTexture()
          when renderedSharedTexture != null:
        return renderedSharedTexture(_that.field0);
      case WorkerResponse_Scope() when scope != null:
        return scope(_that.field0);
      case WorkerResponse_Sampled() when sampled != null:
        return sampled(_that.field0);
      case WorkerResponse_PlaybackEnded() when playbackEnded != null:
        return playbackEnded();
      case WorkerResponse_CacheFilled() when cacheFilled != null:
        return cacheFilled();
      case WorkerResponse_RenderProgress() when renderProgress != null:
        return renderProgress(_that.field0);
      case WorkerResponse_FrameProfile() when frameProfile != null:
        return frameProfile(_that.field0);
      case WorkerResponse_DeviceReset() when deviceReset != null:
        return deviceReset();
      case WorkerResponse_NoGraphics() when noGraphics != null:
        return noGraphics();
      case WorkerResponse_PlainStart() when plainStart != null:
        return plainStart(_that.untilDriverChanges);
      case WorkerResponse_FrameOverBudget() when frameOverBudget != null:
        return frameOverBudget(_that.field0);
      case _:
        return null;
    }
  }
}

/// @nodoc

class WorkerResponse_RenderedDMABuf extends WorkerResponse {
  const WorkerResponse_RenderedDMABuf(this.field0) : super._();

  final BridgeSharedFrameInfoLinux field0;

  /// Create a copy of WorkerResponse
  /// with the given fields replaced by the non-null parameter values.
  @JsonKey(includeFromJson: false, includeToJson: false)
  @pragma('vm:prefer-inline')
  $WorkerResponse_RenderedDMABufCopyWith<WorkerResponse_RenderedDMABuf>
      get copyWith => _$WorkerResponse_RenderedDMABufCopyWithImpl<
          WorkerResponse_RenderedDMABuf>(this, _$identity);

  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        (other.runtimeType == runtimeType &&
            other is WorkerResponse_RenderedDMABuf &&
            (identical(other.field0, field0) || other.field0 == field0));
  }

  @override
  int get hashCode => Object.hash(runtimeType, field0);

  @override
  String toString() {
    return 'WorkerResponse.renderedDmaBuf(field0: $field0)';
  }
}

/// @nodoc
abstract mixin class $WorkerResponse_RenderedDMABufCopyWith<$Res>
    implements $WorkerResponseCopyWith<$Res> {
  factory $WorkerResponse_RenderedDMABufCopyWith(
          WorkerResponse_RenderedDMABuf value,
          $Res Function(WorkerResponse_RenderedDMABuf) _then) =
      _$WorkerResponse_RenderedDMABufCopyWithImpl;
  @useResult
  $Res call({BridgeSharedFrameInfoLinux field0});
}

/// @nodoc
class _$WorkerResponse_RenderedDMABufCopyWithImpl<$Res>
    implements $WorkerResponse_RenderedDMABufCopyWith<$Res> {
  _$WorkerResponse_RenderedDMABufCopyWithImpl(this._self, this._then);

  final WorkerResponse_RenderedDMABuf _self;
  final $Res Function(WorkerResponse_RenderedDMABuf) _then;

  /// Create a copy of WorkerResponse
  /// with the given fields replaced by the non-null parameter values.
  @pragma('vm:prefer-inline')
  $Res call({
    Object? field0 = null,
  }) {
    return _then(WorkerResponse_RenderedDMABuf(
      null == field0
          ? _self.field0
          : field0 // ignore: cast_nullable_to_non_nullable
              as BridgeSharedFrameInfoLinux,
    ));
  }
}

/// @nodoc

class WorkerResponse_RenderedSharedTexture extends WorkerResponse {
  const WorkerResponse_RenderedSharedTexture(this.field0) : super._();

  final BridgeSharedFrameInfo field0;

  /// Create a copy of WorkerResponse
  /// with the given fields replaced by the non-null parameter values.
  @JsonKey(includeFromJson: false, includeToJson: false)
  @pragma('vm:prefer-inline')
  $WorkerResponse_RenderedSharedTextureCopyWith<
          WorkerResponse_RenderedSharedTexture>
      get copyWith => _$WorkerResponse_RenderedSharedTextureCopyWithImpl<
          WorkerResponse_RenderedSharedTexture>(this, _$identity);

  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        (other.runtimeType == runtimeType &&
            other is WorkerResponse_RenderedSharedTexture &&
            (identical(other.field0, field0) || other.field0 == field0));
  }

  @override
  int get hashCode => Object.hash(runtimeType, field0);

  @override
  String toString() {
    return 'WorkerResponse.renderedSharedTexture(field0: $field0)';
  }
}

/// @nodoc
abstract mixin class $WorkerResponse_RenderedSharedTextureCopyWith<$Res>
    implements $WorkerResponseCopyWith<$Res> {
  factory $WorkerResponse_RenderedSharedTextureCopyWith(
          WorkerResponse_RenderedSharedTexture value,
          $Res Function(WorkerResponse_RenderedSharedTexture) _then) =
      _$WorkerResponse_RenderedSharedTextureCopyWithImpl;
  @useResult
  $Res call({BridgeSharedFrameInfo field0});
}

/// @nodoc
class _$WorkerResponse_RenderedSharedTextureCopyWithImpl<$Res>
    implements $WorkerResponse_RenderedSharedTextureCopyWith<$Res> {
  _$WorkerResponse_RenderedSharedTextureCopyWithImpl(this._self, this._then);

  final WorkerResponse_RenderedSharedTexture _self;
  final $Res Function(WorkerResponse_RenderedSharedTexture) _then;

  /// Create a copy of WorkerResponse
  /// with the given fields replaced by the non-null parameter values.
  @pragma('vm:prefer-inline')
  $Res call({
    Object? field0 = null,
  }) {
    return _then(WorkerResponse_RenderedSharedTexture(
      null == field0
          ? _self.field0
          : field0 // ignore: cast_nullable_to_non_nullable
              as BridgeSharedFrameInfo,
    ));
  }
}

/// @nodoc

class WorkerResponse_Scope extends WorkerResponse {
  const WorkerResponse_Scope(this.field0) : super._();

  final BridgeScopeTrace field0;

  /// Create a copy of WorkerResponse
  /// with the given fields replaced by the non-null parameter values.
  @JsonKey(includeFromJson: false, includeToJson: false)
  @pragma('vm:prefer-inline')
  $WorkerResponse_ScopeCopyWith<WorkerResponse_Scope> get copyWith =>
      _$WorkerResponse_ScopeCopyWithImpl<WorkerResponse_Scope>(
          this, _$identity);

  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        (other.runtimeType == runtimeType &&
            other is WorkerResponse_Scope &&
            (identical(other.field0, field0) || other.field0 == field0));
  }

  @override
  int get hashCode => Object.hash(runtimeType, field0);

  @override
  String toString() {
    return 'WorkerResponse.scope(field0: $field0)';
  }
}

/// @nodoc
abstract mixin class $WorkerResponse_ScopeCopyWith<$Res>
    implements $WorkerResponseCopyWith<$Res> {
  factory $WorkerResponse_ScopeCopyWith(WorkerResponse_Scope value,
          $Res Function(WorkerResponse_Scope) _then) =
      _$WorkerResponse_ScopeCopyWithImpl;
  @useResult
  $Res call({BridgeScopeTrace field0});
}

/// @nodoc
class _$WorkerResponse_ScopeCopyWithImpl<$Res>
    implements $WorkerResponse_ScopeCopyWith<$Res> {
  _$WorkerResponse_ScopeCopyWithImpl(this._self, this._then);

  final WorkerResponse_Scope _self;
  final $Res Function(WorkerResponse_Scope) _then;

  /// Create a copy of WorkerResponse
  /// with the given fields replaced by the non-null parameter values.
  @pragma('vm:prefer-inline')
  $Res call({
    Object? field0 = null,
  }) {
    return _then(WorkerResponse_Scope(
      null == field0
          ? _self.field0
          : field0 // ignore: cast_nullable_to_non_nullable
              as BridgeScopeTrace,
    ));
  }
}

/// @nodoc

class WorkerResponse_Sampled extends WorkerResponse {
  const WorkerResponse_Sampled(this.field0) : super._();

  final BridgeSampledPixels field0;

  /// Create a copy of WorkerResponse
  /// with the given fields replaced by the non-null parameter values.
  @JsonKey(includeFromJson: false, includeToJson: false)
  @pragma('vm:prefer-inline')
  $WorkerResponse_SampledCopyWith<WorkerResponse_Sampled> get copyWith =>
      _$WorkerResponse_SampledCopyWithImpl<WorkerResponse_Sampled>(
          this, _$identity);

  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        (other.runtimeType == runtimeType &&
            other is WorkerResponse_Sampled &&
            (identical(other.field0, field0) || other.field0 == field0));
  }

  @override
  int get hashCode => Object.hash(runtimeType, field0);

  @override
  String toString() {
    return 'WorkerResponse.sampled(field0: $field0)';
  }
}

/// @nodoc
abstract mixin class $WorkerResponse_SampledCopyWith<$Res>
    implements $WorkerResponseCopyWith<$Res> {
  factory $WorkerResponse_SampledCopyWith(WorkerResponse_Sampled value,
          $Res Function(WorkerResponse_Sampled) _then) =
      _$WorkerResponse_SampledCopyWithImpl;
  @useResult
  $Res call({BridgeSampledPixels field0});
}

/// @nodoc
class _$WorkerResponse_SampledCopyWithImpl<$Res>
    implements $WorkerResponse_SampledCopyWith<$Res> {
  _$WorkerResponse_SampledCopyWithImpl(this._self, this._then);

  final WorkerResponse_Sampled _self;
  final $Res Function(WorkerResponse_Sampled) _then;

  /// Create a copy of WorkerResponse
  /// with the given fields replaced by the non-null parameter values.
  @pragma('vm:prefer-inline')
  $Res call({
    Object? field0 = null,
  }) {
    return _then(WorkerResponse_Sampled(
      null == field0
          ? _self.field0
          : field0 // ignore: cast_nullable_to_non_nullable
              as BridgeSampledPixels,
    ));
  }
}

/// @nodoc

class WorkerResponse_PlaybackEnded extends WorkerResponse {
  const WorkerResponse_PlaybackEnded() : super._();

  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        (other.runtimeType == runtimeType &&
            other is WorkerResponse_PlaybackEnded);
  }

  @override
  int get hashCode => runtimeType.hashCode;

  @override
  String toString() {
    return 'WorkerResponse.playbackEnded()';
  }
}

/// @nodoc

class WorkerResponse_CacheFilled extends WorkerResponse {
  const WorkerResponse_CacheFilled() : super._();

  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        (other.runtimeType == runtimeType &&
            other is WorkerResponse_CacheFilled);
  }

  @override
  int get hashCode => runtimeType.hashCode;

  @override
  String toString() {
    return 'WorkerResponse.cacheFilled()';
  }
}

/// @nodoc

class WorkerResponse_RenderProgress extends WorkerResponse {
  const WorkerResponse_RenderProgress(this.field0) : super._();

  final BridgeRenderProgress field0;

  /// Create a copy of WorkerResponse
  /// with the given fields replaced by the non-null parameter values.
  @JsonKey(includeFromJson: false, includeToJson: false)
  @pragma('vm:prefer-inline')
  $WorkerResponse_RenderProgressCopyWith<WorkerResponse_RenderProgress>
      get copyWith => _$WorkerResponse_RenderProgressCopyWithImpl<
          WorkerResponse_RenderProgress>(this, _$identity);

  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        (other.runtimeType == runtimeType &&
            other is WorkerResponse_RenderProgress &&
            (identical(other.field0, field0) || other.field0 == field0));
  }

  @override
  int get hashCode => Object.hash(runtimeType, field0);

  @override
  String toString() {
    return 'WorkerResponse.renderProgress(field0: $field0)';
  }
}

/// @nodoc
abstract mixin class $WorkerResponse_RenderProgressCopyWith<$Res>
    implements $WorkerResponseCopyWith<$Res> {
  factory $WorkerResponse_RenderProgressCopyWith(
          WorkerResponse_RenderProgress value,
          $Res Function(WorkerResponse_RenderProgress) _then) =
      _$WorkerResponse_RenderProgressCopyWithImpl;
  @useResult
  $Res call({BridgeRenderProgress field0});
}

/// @nodoc
class _$WorkerResponse_RenderProgressCopyWithImpl<$Res>
    implements $WorkerResponse_RenderProgressCopyWith<$Res> {
  _$WorkerResponse_RenderProgressCopyWithImpl(this._self, this._then);

  final WorkerResponse_RenderProgress _self;
  final $Res Function(WorkerResponse_RenderProgress) _then;

  /// Create a copy of WorkerResponse
  /// with the given fields replaced by the non-null parameter values.
  @pragma('vm:prefer-inline')
  $Res call({
    Object? field0 = null,
  }) {
    return _then(WorkerResponse_RenderProgress(
      null == field0
          ? _self.field0
          : field0 // ignore: cast_nullable_to_non_nullable
              as BridgeRenderProgress,
    ));
  }
}

/// @nodoc

class WorkerResponse_FrameProfile extends WorkerResponse {
  const WorkerResponse_FrameProfile(this.field0) : super._();

  final BridgeFrameProfile field0;

  /// Create a copy of WorkerResponse
  /// with the given fields replaced by the non-null parameter values.
  @JsonKey(includeFromJson: false, includeToJson: false)
  @pragma('vm:prefer-inline')
  $WorkerResponse_FrameProfileCopyWith<WorkerResponse_FrameProfile>
      get copyWith => _$WorkerResponse_FrameProfileCopyWithImpl<
          WorkerResponse_FrameProfile>(this, _$identity);

  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        (other.runtimeType == runtimeType &&
            other is WorkerResponse_FrameProfile &&
            (identical(other.field0, field0) || other.field0 == field0));
  }

  @override
  int get hashCode => Object.hash(runtimeType, field0);

  @override
  String toString() {
    return 'WorkerResponse.frameProfile(field0: $field0)';
  }
}

/// @nodoc
abstract mixin class $WorkerResponse_FrameProfileCopyWith<$Res>
    implements $WorkerResponseCopyWith<$Res> {
  factory $WorkerResponse_FrameProfileCopyWith(
          WorkerResponse_FrameProfile value,
          $Res Function(WorkerResponse_FrameProfile) _then) =
      _$WorkerResponse_FrameProfileCopyWithImpl;
  @useResult
  $Res call({BridgeFrameProfile field0});
}

/// @nodoc
class _$WorkerResponse_FrameProfileCopyWithImpl<$Res>
    implements $WorkerResponse_FrameProfileCopyWith<$Res> {
  _$WorkerResponse_FrameProfileCopyWithImpl(this._self, this._then);

  final WorkerResponse_FrameProfile _self;
  final $Res Function(WorkerResponse_FrameProfile) _then;

  /// Create a copy of WorkerResponse
  /// with the given fields replaced by the non-null parameter values.
  @pragma('vm:prefer-inline')
  $Res call({
    Object? field0 = null,
  }) {
    return _then(WorkerResponse_FrameProfile(
      null == field0
          ? _self.field0
          : field0 // ignore: cast_nullable_to_non_nullable
              as BridgeFrameProfile,
    ));
  }
}

/// @nodoc

class WorkerResponse_DeviceReset extends WorkerResponse {
  const WorkerResponse_DeviceReset() : super._();

  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        (other.runtimeType == runtimeType &&
            other is WorkerResponse_DeviceReset);
  }

  @override
  int get hashCode => runtimeType.hashCode;

  @override
  String toString() {
    return 'WorkerResponse.deviceReset()';
  }
}

/// @nodoc

class WorkerResponse_NoGraphics extends WorkerResponse {
  const WorkerResponse_NoGraphics() : super._();

  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        (other.runtimeType == runtimeType &&
            other is WorkerResponse_NoGraphics);
  }

  @override
  int get hashCode => runtimeType.hashCode;

  @override
  String toString() {
    return 'WorkerResponse.noGraphics()';
  }
}

/// @nodoc

class WorkerResponse_PlainStart extends WorkerResponse {
  const WorkerResponse_PlainStart({required this.untilDriverChanges})
      : super._();

  final bool untilDriverChanges;

  /// Create a copy of WorkerResponse
  /// with the given fields replaced by the non-null parameter values.
  @JsonKey(includeFromJson: false, includeToJson: false)
  @pragma('vm:prefer-inline')
  $WorkerResponse_PlainStartCopyWith<WorkerResponse_PlainStart> get copyWith =>
      _$WorkerResponse_PlainStartCopyWithImpl<WorkerResponse_PlainStart>(
          this, _$identity);

  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        (other.runtimeType == runtimeType &&
            other is WorkerResponse_PlainStart &&
            (identical(other.untilDriverChanges, untilDriverChanges) ||
                other.untilDriverChanges == untilDriverChanges));
  }

  @override
  int get hashCode => Object.hash(runtimeType, untilDriverChanges);

  @override
  String toString() {
    return 'WorkerResponse.plainStart(untilDriverChanges: $untilDriverChanges)';
  }
}

/// @nodoc
abstract mixin class $WorkerResponse_PlainStartCopyWith<$Res>
    implements $WorkerResponseCopyWith<$Res> {
  factory $WorkerResponse_PlainStartCopyWith(WorkerResponse_PlainStart value,
          $Res Function(WorkerResponse_PlainStart) _then) =
      _$WorkerResponse_PlainStartCopyWithImpl;
  @useResult
  $Res call({bool untilDriverChanges});
}

/// @nodoc
class _$WorkerResponse_PlainStartCopyWithImpl<$Res>
    implements $WorkerResponse_PlainStartCopyWith<$Res> {
  _$WorkerResponse_PlainStartCopyWithImpl(this._self, this._then);

  final WorkerResponse_PlainStart _self;
  final $Res Function(WorkerResponse_PlainStart) _then;

  /// Create a copy of WorkerResponse
  /// with the given fields replaced by the non-null parameter values.
  @pragma('vm:prefer-inline')
  $Res call({
    Object? untilDriverChanges = null,
  }) {
    return _then(WorkerResponse_PlainStart(
      untilDriverChanges: null == untilDriverChanges
          ? _self.untilDriverChanges
          : untilDriverChanges // ignore: cast_nullable_to_non_nullable
              as bool,
    ));
  }
}

/// @nodoc

class WorkerResponse_FrameOverBudget extends WorkerResponse {
  const WorkerResponse_FrameOverBudget(this.field0) : super._();

  final BridgeFrameOverBudget field0;

  /// Create a copy of WorkerResponse
  /// with the given fields replaced by the non-null parameter values.
  @JsonKey(includeFromJson: false, includeToJson: false)
  @pragma('vm:prefer-inline')
  $WorkerResponse_FrameOverBudgetCopyWith<WorkerResponse_FrameOverBudget>
      get copyWith => _$WorkerResponse_FrameOverBudgetCopyWithImpl<
          WorkerResponse_FrameOverBudget>(this, _$identity);

  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        (other.runtimeType == runtimeType &&
            other is WorkerResponse_FrameOverBudget &&
            (identical(other.field0, field0) || other.field0 == field0));
  }

  @override
  int get hashCode => Object.hash(runtimeType, field0);

  @override
  String toString() {
    return 'WorkerResponse.frameOverBudget(field0: $field0)';
  }
}

/// @nodoc
abstract mixin class $WorkerResponse_FrameOverBudgetCopyWith<$Res>
    implements $WorkerResponseCopyWith<$Res> {
  factory $WorkerResponse_FrameOverBudgetCopyWith(
          WorkerResponse_FrameOverBudget value,
          $Res Function(WorkerResponse_FrameOverBudget) _then) =
      _$WorkerResponse_FrameOverBudgetCopyWithImpl;
  @useResult
  $Res call({BridgeFrameOverBudget field0});
}

/// @nodoc
class _$WorkerResponse_FrameOverBudgetCopyWithImpl<$Res>
    implements $WorkerResponse_FrameOverBudgetCopyWith<$Res> {
  _$WorkerResponse_FrameOverBudgetCopyWithImpl(this._self, this._then);

  final WorkerResponse_FrameOverBudget _self;
  final $Res Function(WorkerResponse_FrameOverBudget) _then;

  /// Create a copy of WorkerResponse
  /// with the given fields replaced by the non-null parameter values.
  @pragma('vm:prefer-inline')
  $Res call({
    Object? field0 = null,
  }) {
    return _then(WorkerResponse_FrameOverBudget(
      null == field0
          ? _self.field0
          : field0 // ignore: cast_nullable_to_non_nullable
              as BridgeFrameOverBudget,
    ));
  }
}

// dart format on
