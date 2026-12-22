import AppKit

final class InputPad: NSView, NSWindowDelegate {
  override var isFlipped: Bool { true }
  override var acceptsFirstResponder: Bool { true }
  private(set) var active = false
  private(set) var presses = 0
  private(set) var clicks = 0
  private(set) var held = Set<UInt16>()
  private(set) var down = false
  private var pointer: NSPoint?
  private var status = "Ready"
  private let zone = NSRect(x: 32, y: 124, width: 656, height: 206)
  private let button = NSButton(title: "Start test", target: nil, action: nil)
  private let mint = NSColor(srgbRed: 0.42, green: 0.94, blue: 0.76, alpha: 1)
  private let muted = NSColor(white: 0.74, alpha: 1)

  init() {
    super.init(frame: NSRect(x: 0, y: 0, width: 720, height: 488))
    button.frame = NSRect(x: 542, y: 422, width: 152, height: 40)
    button.bezelStyle = .rounded
    button.target = self
    button.refusesFirstResponder = true
    button.action = #selector(toggle)
    button.setAccessibilityLabel("Start or stop local input test")
    addSubview(button)
  }
  required init?(coder: NSCoder) { fatalError() }

  @objc func toggle() {
    if active {
      stop("Stopped")
      return
    }
    guard let window, window.isKeyWindow, window.makeFirstResponder(self) else { return }
    presses = 0
    clicks = 0
    active = true
    status = "Listening locally"
    button.title = "Stop test"
    window.acceptsMouseMovedEvents = true
    needsDisplay = true
  }

  private func stop(_ reason: String) {
    guard active else { return }
    active = false
    held.removeAll()
    down = false
    pointer = nil
    window?.acceptsMouseMovedEvents = false
    status = reason
    button.title = "Start test"
    needsDisplay = true
  }

  func windowDidResignKey(_ notification: Notification) { stop("Focus lost") }
  func windowWillClose(_ notification: Notification) { stop("Closed") }
  override func resignFirstResponder() -> Bool {
    stop("Focus lost")
    return true
  }
  override func keyDown(with event: NSEvent) {
    guard active else { return }
    if event.keyCode == 53 {
      stop("Stopped")
      return
    }
    if !event.isARepeat && held.insert(event.keyCode).inserted { presses += 1 }
    needsDisplay = true
  }
  override func keyUp(with event: NSEvent) {
    held.remove(event.keyCode)
    needsDisplay = true
  }
  override func mouseMoved(with event: NSEvent) {
    guard active else { return }
    let p = convert(event.locationInWindow, from: nil)
    pointer = zone.contains(p) ? p : nil
    needsDisplay = true
  }
  override func mouseDown(with event: NSEvent) {
    mouseMoved(with: event)
    guard active, pointer != nil, !down else { return }
    clicks += 1
    down = true
    needsDisplay = true
  }
  override func mouseDragged(with event: NSEvent) { mouseMoved(with: event) }
  override func mouseUp(with event: NSEvent) {
    down = false
    needsDisplay = true
  }

  override func draw(_ dirtyRect: NSRect) {
    NSColor(srgbRed: 0.055, green: 0.075, blue: 0.10, alpha: 1).setFill()
    bounds.fill()
    func label(
      _ s: String, _ x: CGFloat, _ y: CGFloat, _ size: CGFloat,
      _ color: NSColor, _ weight: NSFont.Weight = .regular
    ) {
      (s as NSString).draw(
        at: NSPoint(x: x, y: y),
        withAttributes: [
          .font: NSFont.systemFont(ofSize: size, weight: weight), .foregroundColor: color,
        ])
    }
    label("NEXUS     /     HYPERSHARE", 32, 24, 12, mint, .bold)
    label("Input lab", 32, 48, 32, .white, .bold)
    label("Type a few keys and click inside the grid. Esc stops the test.", 32, 91, 14, muted)
    label("●  " + status, 548, 59, 14, active ? mint : muted, .medium)
    NSColor(white: 1, alpha: 0.055).setFill()
    NSBezierPath(roundedRect: zone, xRadius: 14, yRadius: 14).fill()
    NSColor(white: 1, alpha: 0.16).setFill()
    for x in stride(from: 48, through: 672, by: 24) {
      for y in stride(from: 143, through: 311, by: 24) {
        NSRect(x: x, y: y, width: 2, height: 2).fill()
      }
    }
    if let p = pointer {
      mint.setFill()
      let r: CGFloat = down ? 14 : 7
      NSBezierPath(ovalIn: NSRect(x: p.x - r, y: p.y - r, width: 2 * r, height: 2 * r)).fill()
    } else {
      label(
        active ? "Move the pointer here" : "Start a test to begin", 278, 217, 16, .white, .medium)
    }
    for (i, entry) in [
      ("Key presses", presses), ("Left clicks", clicks),
      ("Currently held", held.count + (down ? 1 : 0)),
    ].enumerated() {
      let x = CGFloat(32 + i * 224)
      label(entry.0, x, 350, 13, muted)
      label(String(entry.1), x, 369, 26, .white, .semibold)
    }
    label("Only this window receives test input. Nothing is saved.", 32, 433, 13, muted)
  }
}

let app = NSApplication.shared
let pad = InputPad()
final class TestWindow: NSWindow { override var isKeyWindow: Bool { true } }
let windowClass: NSWindow.Type =
  CommandLine.arguments.contains("--self-test") ? TestWindow.self : NSWindow.self
let window = windowClass.init(
  contentRect: pad.bounds, styleMask: [.titled, .closable, .miniaturizable],
  backing: .buffered, defer: false)
window.isReleasedWhenClosed = false
window.title = "NEXUS · Input lab"
window.contentView = pad
window.delegate = pad
window.appearance = NSAppearance(named: .darkAqua)
window.center()

func verify() {
  // Direct AppKit dispatch only. Never post to the system event queue.
  func key(_ code: UInt16, _ type: NSEvent.EventType, repeatKey: Bool = false) {
    let event = NSEvent.keyEvent(
      with: type, location: .zero, modifierFlags: [],
      timestamp: 0, windowNumber: window.windowNumber, context: nil,
      characters: "", charactersIgnoringModifiers: "", isARepeat: repeatKey, keyCode: code)!
    window.sendEvent(event)
  }
  func mouse(_ type: NSEvent.EventType) {
    let event = NSEvent.mouseEvent(
      with: type, location: NSPoint(x: 200, y: 250),
      modifierFlags: [], timestamp: 0, windowNumber: window.windowNumber,
      context: nil, eventNumber: 1, clickCount: 1, pressure: 1)!
    if type == .leftMouseDown { pad.mouseDown(with: event) } else { pad.mouseUp(with: event) }
  }
  window.makeFirstResponder(pad)
  key(0, .keyDown)
  precondition(pad.presses == 0)
  pad.toggle()
  precondition(pad.active, "Test window must have focus")
  key(0, .keyDown)
  key(0, .keyDown, repeatKey: true)
  precondition(pad.presses == 1 && pad.held.count == 1)
  key(0, .keyUp)
  precondition(pad.held.isEmpty)
  mouse(.leftMouseDown)
  precondition(pad.down && pad.clicks == 1)
  mouse(.leftMouseUp)
  precondition(!pad.down)
  key(1, .keyDown)
  key(53, .keyDown)
  precondition(!pad.active && pad.held.isEmpty)
  pad.toggle()
  precondition(pad.presses == 0 && pad.clicks == 0)
  key(1, .keyDown)
  mouse(.leftMouseDown)
  precondition(pad.down && !pad.held.isEmpty)
  NotificationCenter.default.post(name: NSWindow.didResignKeyNotification, object: window)
  precondition(!pad.active && !pad.down && pad.held.isEmpty)
  key(0, .keyDown)
  precondition(pad.presses == 1)
  print("PASS: idle, key repeat, release, click, Escape, restart, focus loss")
}

final class Delegate: NSObject, NSApplicationDelegate {
  func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool { true }
}
let delegate = Delegate()
app.delegate = delegate
if CommandLine.arguments.dropFirst().elementsEqual(["--self-test"]) {
  app.finishLaunching()
  window.makeKey()
  verify()
} else if CommandLine.arguments.count == 1 {
  app.setActivationPolicy(.regular)
  let menu = NSMenu()
  let item = menu.addItem(withTitle: "NEXUS", action: nil, keyEquivalent: "")
  let submenu = NSMenu()
  submenu.addItem(
    withTitle: "Quit NEXUS", action: #selector(NSApplication.terminate(_:)), keyEquivalent: "q")
  item.submenu = submenu
  app.mainMenu = menu
  window.makeKeyAndOrderFront(nil)
  app.activate(ignoringOtherApps: true)
  DispatchQueue.main.asyncAfter(deadline: .now() + 0.6) {
    print("Visible: \(window.isVisible), focused: \(window.isKeyWindow), active: \(pad.active)")
    fflush(stdout)
  }
  app.run()
} else {
  print("Usage: scripts/input-lab [--self-test]")
  exit(2)
}
