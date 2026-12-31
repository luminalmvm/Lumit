import Carbon
import Cocoa
import FlutterMacOS
import UserNotifications

class MainFlutterWindow: NSWindow {
  // The zero-copy Viewer bridge: the 'lumit/viewer_texture' channel and the
  // IOSurface textures registered on it. Every window's views draw from the one
  // engine, so one serves all.
  private(set) var viewerTextureBridge: ViewerTextureBridge?

  /// The name AppKit files this window's frame under in the user's defaults.
  private static let savedFrameName = "LumitMainWindow"

  /// Whether the window was zoomed, which the saved frame does not say.
  private static let savedZoomedName = "LumitMainWindowZoomed"

  /// The floating windows Dart has handed over (lib/shell/pop_out.dart), by
  /// handle, with what watches each one.
  private var adopted: [Int: [NSObjectProtocol]] = [:]

  /// Messages to Dart waiting for things to settle: by window handle, and 0
  /// for the displays.
  private var settling: [Int: DispatchWorkItem] = [:]

  /// The floating windows hidden with this one, front to back, to show again
  /// with it.
  private var hiddenFloating: [Int] = []

  /// Where each floating window last stood un-zoomed and not full screen,
  /// which AppKit does not say once it is either.
  private var normalFrames: [Int: NSRect] = [:]

  /// Quiet floating windows just shown, by handle, watched for a moment in
  /// case they take the keyboard again.
  private var quieting: [Int: NSObjectProtocol] = [:]

  /// The outline of the window a dragged panel would make, made once and
  /// kept, and the colour it was last drawn in.
  private var ghost: NSWindow?
  private var ghostColour: Int?

  /// Settings says closing the window keeps Lumit running in the menu bar
  /// (lib/state/background.dart).
  private var keepRunning = false

  private var hidingAfterFullScreen = false

  /// Started at sign-in and not shown yet.
  private var startedHidden = false

  private var statusItem: NSStatusItem?
  private var windowChannel: FlutterMethodChannel?

  /// How tall Lumit's top line is (lib/shell/window_frame.dart), so the
  /// window's buttons sit in its middle, and what the line was last told.
  private var lineHeight: CGFloat = 0
  private var toldChrome: NSDictionary?

  private func placeWindowButtons() {
    guard lineHeight > 0, !styleMask.contains(.fullScreen),
      let close = standardWindowButton(.closeButton),
      let container = close.superview?.superview
    else { return }
    let height = max(lineHeight, close.frame.height + 4)
    var bar = container.frame
    bar.size.height = height
    bar.origin.y = frame.height - height
    container.frame = bar
    for kind in [NSWindow.ButtonType.closeButton, .miniaturizeButton, .zoomButton] {
      guard let button = standardWindowButton(kind) else { continue }
      button.setFrameOrigin(
        NSPoint(x: button.frame.origin.x, y: ((height - button.frame.height) / 2).rounded()))
    }
  }

  /// What the top line keeps clear of, in points from the window's top left:
  /// the window's buttons, the menu bar when full screen, and the camera.
  private func chrome() -> NSDictionary {
    let full = styleMask.contains(.fullScreen)
    var left: CGFloat = 0
    var right: CGFloat = 0
    var top: CGFloat = 0
    var answer: [String: Any] = ["fullScreen": full]
    let buttons = [NSWindow.ButtonType.closeButton, .miniaturizeButton, .zoomButton]
      .compactMap { standardWindowButton($0) }
      .filter { !$0.isHidden && $0.superview != nil }
      .map { $0.superview!.convert($0.frame, to: nil) }
    if !full, let first = buttons.first {
      let span = buttons.reduce(first) { $0.union($1) }
      if span.midX < frame.width / 2 {
        left = span.maxX + span.minX
      } else {
        right = 2 * frame.width - span.minX - span.maxX
      }
    }
    if full, let screen = screen {
      var band = max(NSApp.mainMenu?.menuBarHeight ?? 0, NSStatusBar.system.thickness)
      if #available(macOS 12.0, *) {
        band = max(band, screen.safeAreaInsets.top)
      }
      top = max(0, band - (screen.frame.maxY - frame.maxY))
    }
    if #available(macOS 12.0, *), let screen = screen,
      let l = screen.auxiliaryTopLeftArea, let r = screen.auxiliaryTopRightArea,
      r.minX > l.maxX, frame.maxY - top > screen.frame.maxY - screen.safeAreaInsets.top
    {
      let local = screen.frame.contains(NSPoint(x: l.midX, y: l.midY)) ? 0 : screen.frame.minX
      answer["notch"] = [Double(l.maxX + local - frame.minX), Double(r.minX + local - frame.minX)]
    }
    answer["left"] = Double(left)
    answer["right"] = Double(right)
    answer["top"] = Double(top)
    return answer as NSDictionary
  }

  private func tellChrome() {
    placeWindowButtons()
    let now = chrome()
    guard now != toldChrome else { return }
    toldChrome = now
    windowChannel?.invokeMethod("chrome", arguments: now)
  }

  /// The start-up splash (lib/shell/splash_window.dart) while it is up: a
  /// window of its own, the shape of its picture.
  private var splash: NSWindow?

  /// Whether Dart has said start-up is over (`splashClose`). Until then this
  /// window is on screen but see-through, so Flutter keeps drawing into it
  /// while the splash is what shows.
  private var handedOver = false

  /// The style's see-through window (lib/state/window_backdrop.dart): the
  /// system's material under Flutter, which leaves its room clear over it.
  private var backdrop: NSVisualEffectView?

  /// "tint" is the desktop's colour, soft and still. "blur" is whatever is
  /// behind the window, blurred. Anything else is a solid window. Answers
  /// whether it is see-through, which it isn't with Reduce transparency on in
  /// System Settings.
  private func setBackdrop(_ args: [String: Any]) -> Bool {
    let kind = args["kind"] as? String ?? ""
    let on = (kind == "tint" || kind == "blur")
      && !NSWorkspace.shared.accessibilityDisplayShouldReduceTransparency
    guard let controller = contentViewController as? FlutterViewController,
      let content = contentView
    else { return false }
    if on {
      let effect = backdrop ?? NSVisualEffectView(frame: content.bounds)
      if backdrop == nil {
        effect.autoresizingMask = [.width, .height]
        effect.blendingMode = .behindWindow
        effect.state = .active
        content.superview?.addSubview(effect, positioned: .below, relativeTo: content)
        backdrop = effect
      }
      effect.frame = content.frame
      effect.material = kind == "tint" ? .underWindowBackground : .hudWindow
      effect.appearance = NSAppearance(
        named: args["dark"] as? Bool == false ? .aqua : .darkAqua)
      isOpaque = false
      backgroundColor = .clear
      controller.backgroundColor = .clear
    } else {
      backdrop?.removeFromSuperview()
      backdrop = nil
      isOpaque = true
      backgroundColor = .windowBackgroundColor
      controller.backgroundColor = nil
    }
    return on
  }

  /// Kept running in the background, closing the window only hides it, and
  /// the floating windows and the Dock icon go with it. Quit in the menu bar
  /// is an ordinary quit.
  ///
  /// Otherwise, with a floating window open, closing this one quits.
  /// FlutterAppDelegate asks Dart first, which asks about unsaved work, and
  /// the floating windows stay where they are, so the next start opens them
  /// there. Closing them one by one first would put their panels back in here.
  override func performClose(_ sender: Any?) {
    guard keepRunning else {
      let floatingOpen = NSApp.windows.contains {
        $0 !== self && ($0.isVisible || $0.isMiniaturized)
          && $0.contentViewController is FlutterViewController
      }
      if floatingOpen {
        NSApp.terminate(nil)
        return
      }
      return super.performClose(sender)
    }
    if styleMask.contains(.fullScreen) {
      hidingAfterFullScreen = true
      toggleFullScreen(nil)
      return
    }
    orderOut(nil)
    hideFloating()
    NSApp.setActivationPolicy(.accessory)
    windowChannel?.invokeMethod("hidden", arguments: nil)
  }

  /// Show the window and bring Lumit to the front, from the menu bar, the
  /// Dock, a second start or another Lumit opening this one's project.
  @objc func reveal() {
    startedHidden = false
    alphaValue = 1
    ignoresMouseEvents = false
    NSApp.setActivationPolicy(.regular)
    if isMiniaturized { deminiaturize(nil) }
    makeKeyAndOrderFront(nil)
    showFloating()
    NSApp.activate(ignoringOtherApps: true)
  }

  /// Hide the floating windows on screen with this one, in the menu bar or
  /// the Dock.
  private func hideFloating() {
    let shown = adoptedOnScreen
    shown.forEach { $0.orderOut(nil) }
    hiddenFloating += shown.map { Self.handle(of: $0) }
  }

  /// Bring them back above this one, without the keyboard.
  private func showFloating() {
    for handle in hiddenFloating {
      floatingWindow(handle)?.order(.above, relativeTo: windowNumber)
    }
    hiddenFloating = []
  }

  /// A window's handle as Dart has it: the NSWindow's address
  /// (lib/shell/pop_out_handle.dart).
  private static func handle(of window: NSWindow) -> Int {
    Int(bitPattern: Unmanaged.passUnretained(window).toOpaque())
  }

  /// The floating window Dart names by `handle`, or nil once it has gone. The
  /// handle is only ever compared with the windows there are, never followed.
  private func floatingWindow(_ handle: Int) -> NSWindow? {
    NSApp.windows.first { $0 !== self && Self.handle(of: $0) == handle }
  }

  /// The adopted floating windows on screen on any Space, front to back.
  private var adoptedOnScreen: [NSWindow] {
    (NSWindow.windowNumbers(options: .allSpaces) ?? [])
      .compactMap { NSApp.window(withWindowNumber: $0.intValue) }
      .filter { adopted[Self.handle(of: $0)] != nil }
  }

  /// A rectangle as Dart has it, `[x, y, width, height]` down from the top
  /// of the primary display (lib/shell/pop_out.dart). AppKit's run up from
  /// its bottom.
  private static func flipped(_ rect: NSRect) -> [Double] {
    let top = NSScreen.screens.first?.frame.maxY ?? 0
    return [rect.minX, top - rect.maxY, rect.width, rect.height].map { Double($0) }
  }

  /// One of Dart's rectangles as AppKit's.
  private static func unflipped(_ raw: Any?) -> NSRect? {
    guard let n = raw as? [NSNumber], n.count == 4 else { return nil }
    let top = NSScreen.screens.first?.frame.maxY ?? 0
    let height = CGFloat(n[3].doubleValue)
    return NSRect(
      x: CGFloat(n[0].doubleValue), y: top - CGFloat(n[1].doubleValue) - height,
      width: CGFloat(n[2].doubleValue), height: height)
  }

  /// Do `act` once nothing has changed for `delay` seconds, so a drag across
  /// the screen is one message to Dart, not a hundred.
  private func whenStill(_ key: Int, after delay: Double, _ act: @escaping () -> Void) {
    settling[key]?.cancel()
    let work = DispatchWorkItem { [weak self] in
      self?.settling[key] = nil
      act()
    }
    settling[key] = work
    DispatchQueue.main.asyncAfter(deadline: .now() + delay, execute: work)
  }

  /// The engine makes each window key as it shows it, which a window reopened
  /// at start or a video monitor must not keep. The keyboard comes back here
  /// now, and once more if the window takes it again in the next second,
  /// before its first frame.
  private func quieten(_ floating: NSWindow, _ handle: Int) {
    guard isVisible else { return }
    makeKey()
    guard quieting[handle] == nil else { return }
    quieting[handle] = NotificationCenter.default.addObserver(
      forName: NSWindow.didBecomeKeyNotification, object: floating, queue: .main
    ) { [weak self] _ in
      guard let self = self, let watch = self.quieting.removeValue(forKey: handle) else { return }
      NotificationCenter.default.removeObserver(watch)
      self.makeKey()
    }
    DispatchQueue.main.asyncAfter(deadline: .now() + 1) { [weak self] in
      if let watch = self?.quieting.removeValue(forKey: handle) {
        NotificationCenter.default.removeObserver(watch)
      }
    }
  }

  /// Floating windows and displays (lib/shell/pop_out.dart). A call may name
  /// a floating window by its handle, and one naming a window that has gone
  /// answers false. A call naming none is about this window.
  private func answerWindows(_ call: FlutterMethodCall, _ result: FlutterResult) {
    let args = call.arguments as? [String: Any] ?? [:]
    let handle = args["window"] as? Int
    let floating = handle.flatMap { floatingWindow($0) }
    if handle != nil && floating == nil {
      return result(false)
    }
    let window = floating ?? self
    switch call.method {
    case "adopt":
      if let floating = floating, let handle = handle {
        floating.level = args["onTop"] as? Bool == true ? .floating : .normal
        if let width = args["minWidth"] as? Int, let height = args["minHeight"] as? Int {
          floating.contentMinSize = NSSize(width: width, height: height)
        }
        // It can sit beside this window when this one is full screen.
        floating.collectionBehavior.insert(.fullScreenAuxiliary)
        if adopted[handle] == nil {
          if !floating.isZoomed && !floating.styleMask.contains(.fullScreen) {
            normalFrames[handle] = floating.frame
          }
          let center = NotificationCenter.default
          var watching: [NSObjectProtocol] = []
          for name in [NSWindow.didMoveNotification, NSWindow.didResizeNotification] {
            watching.append(
              center.addObserver(forName: name, object: floating, queue: .main) {
                [weak self, weak floating] _ in
                self?.whenStill(handle, after: 0.3) {
                  guard let self = self, let floating = floating else { return }
                  // Kept once still, so never a frame from partway through
                  // zooming or going full screen.
                  if !floating.isZoomed && !floating.styleMask.contains(.fullScreen) {
                    self.normalFrames[handle] = floating.frame
                  }
                  self.windowChannel?.invokeMethod("windowMoved", arguments: ["window": handle])
                }
              })
          }
          watching.append(
            center.addObserver(
              forName: NSWindow.willCloseNotification, object: floating, queue: .main
            ) { [weak self] _ in
              guard let self = self else { return }
              self.adopted.removeValue(forKey: handle)?.forEach {
                NotificationCenter.default.removeObserver($0)
              }
              self.settling.removeValue(forKey: handle)?.cancel()
              self.hiddenFloating.removeAll { $0 == handle }
              self.normalFrames[handle] = nil
            })
          adopted[handle] = watching
        }
        if args["quiet"] as? Bool == true {
          quieten(floating, handle)
        }
      }
      result(nil)
    case "frame":
      // Zoomed or full screen, a floating window answers where it last stood
      // as neither. The main window has none kept, so it answers its frame.
      let fullScreen = window.styleMask.contains(.fullScreen)
      var bounds = window.frame
      if window.isZoomed || fullScreen, let handle = handle, let normal = normalFrames[handle] {
        bounds = normal
      }
      var answer: [String: Any] = [
        "bounds": Self.flipped(bounds),
        "maximised": window.isZoomed,
        "minimised": window.isMiniaturized,
        "fullScreen": fullScreen,
        "client": Self.flipped(window.contentRect(forFrameRect: window.frame)),
        "scale": 1.0,
      ]
      if let screen = window.screen {
        answer["display"] = Self.flipped(screen.frame)
        answer["work"] = Self.flipped(screen.visibleFrame)
      }
      result(answer)
    case "setFrame":
      // Placed as it is un-zoomed, then zoomed or not. Nothing here makes it
      // key, so the keyboard stays where it was.
      if let floating = floating, let handle = handle,
        let bounds = Self.unflipped(args["bounds"])
      {
        let zoomed = args["maximised"] as? Bool == true
        if floating.isZoomed && !zoomed {
          floating.zoom(nil)
        }
        floating.setFrame(bounds, display: true)
        normalFrames[handle] = bounds
        if zoomed && !floating.isZoomed {
          floating.zoom(nil)
        }
      }
      result(nil)
    case "onTop":
      floating?.level = args["on"] as? Bool == true ? .floating : .normal
      result(nil)
    case "monitor":
      // A video monitor: no frame, over the display's menu bar, on every
      // Space and beside full screen. Borderless, it cannot become key again,
      // and the keyboard the engine gave it as it showed comes back here.
      if let floating = floating, let handle = handle,
        let display = Self.unflipped(args["display"])
      {
        floating.styleMask = [.borderless]
        floating.level = .statusBar
        floating.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary]
        floating.hasShadow = false
        floating.setFrame(display, display: true)
        floating.orderFrontRegardless()
        quieten(floating, handle)
      }
      result(nil)
    case "displays":
      result(
        NSScreen.screens.enumerated().map { index, screen in
          [
            "name": screen.localizedName,
            "bounds": Self.flipped(screen.frame),
            "work": Self.flipped(screen.visibleFrame),
            "scale": 1.0,
            "primary": index == 0,
          ] as [String: Any]
        })
    case "ghost":
      // Above everything, and the pointer and the keyboard pass straight
      // through it. The layer draws the fill and the edge at any size.
      guard let rect = Self.unflipped(args["rect"]) else {
        ghost?.orderOut(nil)
        return result(nil)
      }
      let outline =
        ghost
        ?? NSWindow(contentRect: rect, styleMask: .borderless, backing: .buffered, defer: false)
      if ghost == nil {
        outline.isReleasedWhenClosed = false
        outline.ignoresMouseEvents = true
        outline.isOpaque = false
        outline.backgroundColor = .clear
        outline.hasShadow = false
        outline.level = .popUpMenu
        outline.collectionBehavior = [.canJoinAllSpaces, .transient, .ignoresCycle]
        outline.contentView?.wantsLayer = true
        ghost = outline
      }
      let colour = args["colour"] as? Int ?? 0
      if colour != ghostColour, let layer = outline.contentView?.layer {
        // 0xAARRGGBB, drawn as the Windows runner draws it: the edge solid
        // and the fill at about 18%, whatever the colour's own alpha.
        let edge = NSColor(
          srgbRed: CGFloat((colour >> 16) & 0xFF) / 255,
          green: CGFloat((colour >> 8) & 0xFF) / 255,
          blue: CGFloat(colour & 0xFF) / 255, alpha: 1)
        layer.borderWidth = 2
        layer.borderColor = edge.cgColor
        layer.backgroundColor = edge.withAlphaComponent(0.18).cgColor
        ghostColour = colour
      }
      if outline.frame != rect {
        outline.setFrame(rect, display: true)
      }
      outline.orderFrontRegardless()
      result(nil)
    case "minimise":
      window.miniaturize(nil)
      result(window.isZoomed)
    case "maximise":
      window.zoom(nil)
      result(window.isZoomed)
    case "close":
      // A floating window's close button asks the engine's delegate, which
      // asks Dart and says no. performClose would beep at that no, and at a
      // monitor, which has no close button, so the delegate is asked here.
      if floating != nil {
        _ = window.delegate?.windowShouldClose?(window)
      } else {
        performClose(nil)
      }
      result(window.isZoomed)
    case "drag":
      // The top line stands in the title bar, so a drag on it is handed back.
      if floating == nil, !styleMask.contains(.fullScreen), let event = currentEvent,
        event.type == .leftMouseDown || event.type == .leftMouseDragged
      {
        performDrag(with: event)
      }
      result(window.isZoomed)
    case "titleDoubleClick":
      // What System Settings says a double-click on a title bar does.
      switch UserDefaults.standard.string(forKey: "AppleActionOnDoubleClick") {
      case "Minimize": window.miniaturize(nil)
      case "None": break
      default: window.zoom(nil)
      }
      result(window.isZoomed)
    case "state", "maximiseButton":
      result(window.isZoomed)
    case "beginResize":
      result(nil)
    default:
      result(FlutterMethodNotImplemented)
    }
  }

  /// The primary screen, which the splash is centred on.
  private var splashScreen: NSScreen? { NSScreen.screens.first ?? NSScreen.main }

  // What each key types on the layout in use with nothing held, for
  // lib/state/key_layout.dart. Nil when one types nothing.
  private static func keyboardKeys(_ codes: [Int]) -> String? {
    guard let source = TISCopyCurrentKeyboardLayoutInputSource()?.takeRetainedValue(),
      let raw = TISGetInputSourceProperty(source, kTISPropertyUnicodeKeyLayoutData)
    else { return nil }
    let data = Unmanaged<CFData>.fromOpaque(raw).takeUnretainedValue() as Data
    return data.withUnsafeBytes { bytes -> String? in
      guard let layout = bytes.bindMemory(to: UCKeyboardLayout.self).baseAddress else {
        return nil
      }
      var keys = ""
      for code in codes {
        var dead: UInt32 = 0
        var length = 0
        var typed = [UniChar](repeating: 0, count: 4)
        func press(_ key: Int) {
          UCKeyTranslate(
            layout, UInt16(key), UInt16(kUCKeyActionDown), 0, UInt32(LMGetKbdType()), 0,
            &dead, 4, &length, &typed)
        }
        press(code)
        // A dead key types its mark when a space follows.
        if length == 0 && dead != 0 {
          press(kVK_Space)
        }
        guard length > 0 else { return nil }
        keys += String(utf16CodeUnits: typed, count: 1)
      }
      return keys
    }
  }

  /// Put the splash on screen, or give it new pixels: premultiplied RGBA,
  /// "width" by "height", in "bytes". False if it could not.
  private func showSplash(_ args: [String: Any]) -> Bool {
    guard !startedHidden, !handedOver,
      let width = args["width"] as? Int, let height = args["height"] as? Int,
      width > 0, height > 0,
      let data = (args["bytes"] as? FlutterStandardTypedData)?.data,
      data.count >= width * height * 4,
      let provider = CGDataProvider(data: data as CFData),
      let space = CGColorSpace(name: CGColorSpace.sRGB),
      let image = CGImage(
        width: width, height: height, bitsPerComponent: 8, bitsPerPixel: 32,
        bytesPerRow: width * 4, space: space,
        bitmapInfo: CGBitmapInfo(
          rawValue: CGImageAlphaInfo.premultipliedLast.rawValue
            | CGBitmapInfo.byteOrder32Big.rawValue),
        provider: provider, decode: nil, shouldInterpolate: true,
        intent: .defaultIntent)
    else { return false }
    let scale = splashScreen?.backingScaleFactor ?? 1
    let size = NSSize(width: CGFloat(width) / scale, height: CGFloat(height) / scale)
    let window: NSWindow
    if let up = splash {
      window = up
    } else {
      window = NSWindow(
        contentRect: NSRect(origin: .zero, size: size), styleMask: .borderless,
        backing: .buffered, defer: false)
      window.isOpaque = false
      window.backgroundColor = .clear
      window.hasShadow = false
      window.isReleasedWhenClosed = false
      window.isMovableByWindowBackground = true
      let view = NSView(frame: NSRect(origin: .zero, size: size))
      view.wantsLayer = true
      window.contentView = view
      if let frame = splashScreen?.visibleFrame {
        window.setFrameOrigin(
          NSPoint(x: frame.midX - size.width / 2, y: frame.midY - size.height / 2))
      }
      splash = window
    }
    window.contentView?.layer?.contentsScale = scale
    window.contentView?.layer?.contents = image
    if !window.isVisible {
      window.orderFrontRegardless()
    }
    return true
  }

  /// Take the splash down and show this window in its place.
  private func handOver() {
    handedOver = true
    splash?.orderOut(nil)
    splash = nil
    if !startedHidden {
      reveal()
    }
  }

  /// Start Lumit in the menu bar when the person signs in, with a LaunchAgent
  /// that passes --background, or stop doing so.
  private func setOpenAtSignIn(_ on: Bool) {
    let agents = FileManager.default.homeDirectoryForCurrentUser
      .appendingPathComponent("Library/LaunchAgents")
    let label = Bundle.main.bundleIdentifier ?? "io.github.luminalmvm.lumitFlutter"
    let plist = agents.appendingPathComponent("\(label).plist")
    guard on, let exe = Bundle.main.executablePath else {
      try? FileManager.default.removeItem(at: plist)
      return
    }
    try? FileManager.default.createDirectory(at: agents, withIntermediateDirectories: true)
    let agent: NSDictionary = [
      "Label": label, "ProgramArguments": [exe, "--background"], "RunAtLoad": true,
    ]
    try? agent.write(to: plist)
  }

  private func setBackground(_ args: [String: Any]) {
    keepRunning = args["keep"] as? Bool ?? false
    setOpenAtSignIn(keepRunning && args["signIn"] as? Bool == true)
    guard keepRunning else {
      if let item = statusItem {
        NSStatusBar.system.removeStatusItem(item)
        statusItem = nil
      }
      // Started at sign-in with nothing now to come back from: the window is
      // the only way back, so it shows.
      if startedHidden { reveal() }
      return
    }
    let item = statusItem ?? NSStatusBar.system.statusItem(withLength: NSStatusItem.squareLength)
    if let icon = NSApp.applicationIconImage.copy() as? NSImage {
      icon.size = NSSize(width: 18, height: 18)
      item.button?.image = icon
    }
    let menu = NSMenu()
    menu.addItem(withTitle: args["open"] as? String ?? "", action: #selector(reveal), keyEquivalent: "")
      .target = self
    menu.addItem(
      withTitle: args["quit"] as? String ?? "",
      action: #selector(NSApplication.terminate(_:)), keyEquivalent: ""
    ).target = NSApp
    item.menu = menu
    statusItem = item
  }

  /// When Lumit last became the active application, on the clock clicks carry.
  private var activeSince: TimeInterval = 0

  /// A click on this window with a floating one in front should land, as it
  /// does the other way round. The plugin that catches dropped files lays a
  /// view of its own over Flutter's, and only Flutter's says it takes one.
  ///
  /// A click that brings Lumit forward from another application still only
  /// does that. Lumit can be active by the time macOS asks about it, so the
  /// click has to be newer than that.
  private func takeFirstClicks(on view: NSView) {
    NotificationCenter.default.addObserver(
      forName: NSApplication.didBecomeActiveNotification, object: nil, queue: nil
    ) { [weak self] _ in
      self?.activeSince = ProcessInfo.processInfo.systemUptime
    }
    let answer: @convention(block) (NSView, NSEvent?) -> Bool = { [weak self] _, click in
      guard let self = self, let click = click else { return false }
      return NSApp.isActive && click.timestamp > self.activeSince
    }
    for cover in view.subviews where !cover.registeredDraggedTypes.isEmpty {
      class_addMethod(
        type(of: cover), #selector(NSView.acceptsFirstMouse(for:)),
        imp_implementationWithBlock(answer), "B@:@")
    }
  }

  override func awakeFromNib() {
    let flutterViewController = FlutterViewController()
    // The engine opens further windows only if told to before it has a view,
    // and this makes the engine and its first view together. Without the flag,
    // opening a floating window ends Lumit.
    if class_getInstanceVariable(FlutterEngine.self, "_multiViewEnabled") != nil {
      flutterViewController.engine.setValue(true, forKey: "multiViewEnabled")
    }
    let windowFrame = self.frame
    // Lumit's top line is the title bar, with the system's buttons kept in it.
    styleMask.insert(.fullSizeContentView)
    titlebarAppearsTransparent = true
    titleVisibility = .hidden
    self.contentViewController = flutterViewController
    self.setFrame(windowFrame, display: true)

    // The smallest it can be made, as on Windows (windows/runner/
    // win32_window.cpp): room for the default workspace's narrowest panels.
    self.contentMinSize = NSSize(width: 840, height: 560)

    RegisterGeneratedPlugins(registry: flutterViewController)
    takeFirstClicks(on: flutterViewController.view)
    viewerTextureBridge = ViewerTextureBridge(controller: flutterViewController)
    // A double-clicked project or a clicked invite link reaches Dart through
    // the application delegate, which needs this engine to say so on.
    (NSApp.delegate as? AppDelegate)?.opens.attach(to: flutterViewController)
    // An extension's page is a web view Flutter places in its panel.
    ExtensionViewFactory.register(with: flutterViewController)
    // A nightly may wear the regular icon (lib/state/app_icon.dart): a path
    // shows that picture in the Dock, and none puts the bundle's own back. It
    // lasts as long as Lumit runs; the Finder always draws the bundle's.
    FlutterMethodChannel(
      name: "lumit/app_icon",
      binaryMessenger: flutterViewController.engine.binaryMessenger
    ).setMethodCallHandler { call, result in
      NSApp.applicationIconImage = (call.arguments as? String).flatMap {
        NSImage(contentsOfFile: $0)
      }
      result(nil)
    }

    // macOS draws the window's buttons itself, so this channel carries what
    // Settings says about running in the background, Dart asking for the
    // window back, the floating windows and displays, and what the top line
    // keeps clear of.
    let window = FlutterMethodChannel(
      name: "lumit/window",
      binaryMessenger: flutterViewController.engine.binaryMessenger)
    window.setMethodCallHandler { [weak self] call, result in
      switch call.method {
      case "dragPaths":
        let board = NSPasteboard(name: .drag)
        let urls = board.readObjects(forClasses: [NSURL.self],
                                     options: [.urlReadingFileURLsOnly: true]) as? [URL] ?? []
        let legacy = board.propertyList(forType: NSPasteboard.PasteboardType("NSFilenamesPboardType"))
        result(urls.isEmpty ? (legacy as? [String] ?? []) : urls.map(\.path))
        return
      case "splashScale":
        let hidden = self?.startedHidden ?? true
        result(hidden ? nil : Double(self?.splashScreen?.backingScaleFactor ?? 1))
        return
      case "splash":
        result(self?.showSplash(call.arguments as? [String: Any] ?? [:]) ?? false)
        return
      case "splashClose":
        self?.handOver()
      case "background":
        self?.setBackground(call.arguments as? [String: Any] ?? [:])
      case "show":
        self?.reveal()
      case "close":
        self?.performClose(nil)
      case "quitQuestion":
        (NSApp.delegate as? AppDelegate)?.quitQuestion(up: call.arguments as? Bool ?? false)
      case "notify":
        self?.notify(call.arguments as? [String: Any] ?? [:])
      case "backdrop":
        result(self?.setBackdrop(call.arguments as? [String: Any] ?? [:]) ?? false)
        return
      case "keyboardKeys":
        result(MainFlutterWindow.keyboardKeys(call.arguments as? [Int] ?? []))
        return
      case "chrome":
        guard let self = self else { return result(nil) }
        let line = (call.arguments as? [String: Any])?["line"] as? Double ?? 0
        self.lineHeight = CGFloat(line)
        self.placeWindowButtons()
        self.toldChrome = self.chrome()
        result(self.toldChrome)
        return
      default:
        if let self = self {
          self.answerWindows(call, result)
        } else {
          result(nil)
        }
        return
      }
      result(nil)
    }
    windowChannel = window
    // The floating windows stay above this one, as owned windows do on
    // Windows: each time this one comes forward, they are put back in front
    // of it, in the order they were in, without taking the keyboard.
    for name in [NSWindow.didBecomeKeyNotification, NSWindow.didBecomeMainNotification] {
      NotificationCenter.default.addObserver(forName: name, object: self, queue: .main) {
        [weak self] _ in
        guard let self = self else { return }
        for floating in self.adoptedOnScreen where floating.isOnActiveSpace {
          floating.order(.above, relativeTo: self.windowNumber)
        }
      }
    }
    // Minimised, it takes the floating windows into the Dock with it.
    NotificationCenter.default.addObserver(
      forName: NSWindow.didMiniaturizeNotification, object: self, queue: .main
    ) { [weak self] _ in
      self?.hideFloating()
    }
    NotificationCenter.default.addObserver(
      forName: NSWindow.didDeminiaturizeNotification, object: self, queue: .main
    ) { [weak self] _ in
      self?.showFloating()
    }
    // A display plugged in, unplugged or rearranged, told once it settles.
    NotificationCenter.default.addObserver(
      forName: NSApplication.didChangeScreenParametersNotification, object: nil, queue: .main
    ) { [weak self] _ in
      self?.whenStill(0, after: 0.5) {
        self?.windowChannel?.invokeMethod("displaysChanged", arguments: nil)
        self?.tellChrome()
      }
    }
    // The top line follows the window's buttons in and out of full screen,
    // and the camera from one display to another.
    for name in [
      NSWindow.didResizeNotification, NSWindow.didEnterFullScreenNotification,
      NSWindow.didExitFullScreenNotification, NSWindow.didChangeScreenNotification,
    ] {
      NotificationCenter.default.addObserver(forName: name, object: self, queue: .main) {
        [weak self] _ in
        self?.tellChrome()
      }
    }
    NotificationCenter.default.addObserver(
      forName: NSWindow.didExitFullScreenNotification, object: self, queue: .main
    ) { [weak self] _ in
      guard let self, self.hidingAfterFullScreen else { return }
      self.hidingAfterFullScreen = false
      self.performClose(nil)
    }
    // Another keyboard layout picked, from the menu bar or by a shortcut.
    DistributedNotificationCenter.default().addObserver(
      forName: NSNotification.Name(kTISNotifySelectedKeyboardInputSourceChanged as String),
      object: nil, queue: .main
    ) { [weak self] _ in
      self?.windowChannel?.invokeMethod("keyboardLayoutChanged", arguments: nil)
    }
    DistributedNotificationCenter.default().addObserver(
      forName: NSNotification.Name("io.github.luminalmvm.lumitFlutter.reveal"),
      object: String(ProcessInfo.processInfo.processIdentifier), queue: .main
    ) { [weak self] _ in
      self?.reveal()
    }
    // Reduce transparency switched in System Settings: Dart asks for the
    // backdrop again and learns whether it shows.
    NSWorkspace.shared.notificationCenter.addObserver(
      forName: NSWorkspace.accessibilityDisplayOptionsDidChangeNotification,
      object: nil, queue: .main
    ) { [weak self] _ in
      self?.windowChannel?.invokeMethod("backdrop", arguments: nil)
    }

    // Started at sign-in, it waits in the menu bar with no window and no Dock
    // icon until it is opened.
    if CommandLine.arguments.contains("--background") {
      startedHidden = true
      NSApp.setActivationPolicy(.accessory)
      DispatchQueue.main.async { self.orderOut(nil) }
    }

    // See-through until Dart hands over, which it does once the first frame is
    // drawn, splash or no splash. On screen rather than hidden, so Flutter has
    // a window to draw that frame into. If start-up never gets that far, the
    // window shows anyway after ten seconds, as the Windows runner's does, so
    // there is something to close.
    alphaValue = 0
    ignoresMouseEvents = true
    DispatchQueue.main.asyncAfter(deadline: .now() + 10) { [weak self] in
      guard let self = self, !self.handedOver, self.splash == nil, !self.startedHidden
      else { return }
      self.reveal()
    }

    // Open where the last run left the window, and zoomed when there is nothing
    // to go back to. AppKit pulls a restored frame back onto a screen that still
    // exists, but does not save whether it was zoomed, so that is kept beside it.
    if !setFrameUsingName(Self.savedFrameName)
      || (UserDefaults.standard.bool(forKey: Self.savedZoomedName) && !isZoomed)
    {
      zoom(nil)
    }
    setFrameAutosaveName(Self.savedFrameName)
    // Full screen is not zoomed or un-zoomed, so it is left out.
    NotificationCenter.default.addObserver(
      forName: NSWindow.didResizeNotification, object: self, queue: .main
    ) { [weak self] _ in
      guard let self = self, !self.styleMask.contains(.fullScreen) else { return }
      UserDefaults.standard.set(self.isZoomed, forKey: Self.savedZoomedName)
    }

    super.awakeFromNib()
  }

  /// One of the system's notifications, for an export that ended while Lumit
  /// wasn't in front (lib/state/background.dart). Permission is asked the
  /// first time one is about to be shown, not at launch.
  private func notify(_ args: [String: Any]) {
    let title = args["title"] as? String ?? ""
    let body = args["body"] as? String ?? ""
    let center = UNUserNotificationCenter.current()
    center.delegate = self
    center.requestAuthorization(options: [.alert, .sound]) { granted, _ in
      guard granted else { return }
      let content = UNMutableNotificationContent()
      content.title = title
      content.body = body
      content.sound = .default
      center.add(
        UNNotificationRequest(
          identifier: UUID().uuidString, content: content, trigger: nil))
    }
  }
}

extension MainFlutterWindow: UNUserNotificationCenterDelegate {
  /// A click on one of Lumit's notifications brings the window forward.
  func userNotificationCenter(
    _ center: UNUserNotificationCenter, didReceive response: UNNotificationResponse,
    withCompletionHandler completionHandler: @escaping () -> Void
  ) {
    DispatchQueue.main.async { self.reveal() }
    completionHandler()
  }

  /// Shown even with Lumit active, as when it sits in the menu bar.
  func userNotificationCenter(
    _ center: UNUserNotificationCenter, willPresent notification: UNNotification,
    withCompletionHandler completionHandler:
      @escaping (UNNotificationPresentationOptions) -> Void
  ) {
    completionHandler([.banner, .sound])
  }
}
