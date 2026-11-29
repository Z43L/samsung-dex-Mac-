import SwiftUI
import MetalKit
import AppKit
import Carbon.HIToolbox
import CoreProtocol
import DeXMedia
import CoreInput

struct DeXMetalViewport: NSViewRepresentable {
    let renderer: MetalVideoRenderer?
    let mapCommandToCtrl: Bool
    let onMouse: (MouseEventMessage) -> Void
    let onKeyboard: (KeyboardEventMessage) -> Void
    let onPasteFromMac: () -> Void
    let onDropFiles: ([URL]) -> Void
    @Binding var isDropTargeted: Bool

    func makeNSView(context: Context) -> InteractiveDeXMTKView {
        let view = InteractiveDeXMTKView()
        view.mapCommandToCtrl = mapCommandToCtrl
        view.onMouse = onMouse
        view.onKeyboard = onKeyboard
        view.onPasteFromMac = onPasteFromMac
        view.onDropFiles = onDropFiles
        view.onDragHoverChanged = { hovering in
            DispatchQueue.main.async {
                isDropTargeted = hovering
            }
        }
        renderer?.configure(view: view)
        return view
    }

    func updateNSView(_ nsView: InteractiveDeXMTKView, context: Context) {
        nsView.mapCommandToCtrl = mapCommandToCtrl
        nsView.onMouse = onMouse
        nsView.onKeyboard = onKeyboard
        nsView.onPasteFromMac = onPasteFromMac
        nsView.onDropFiles = onDropFiles
    }
}

final class InteractiveDeXMTKView: MTKView {
    var mapCommandToCtrl: Bool = true
    var onMouse: ((MouseEventMessage) -> Void)?
    var onKeyboard: ((KeyboardEventMessage) -> Void)?
    var onPasteFromMac: (() -> Void)?
    var onDropFiles: (([URL]) -> Void)?
    var onDragHoverChanged: ((Bool) -> Void)?

    private var trackingArea: NSTrackingArea?
    private var pressedButtons: MouseButtonMask = []
    private var lastModifierFlags: NSEvent.ModifierFlags = []

    override init(frame frameRect: CGRect, device: MTLDevice?) {
        super.init(frame: frameRect, device: device)
        registerForDraggedTypes([.fileURL])
    }

    required init(coder: NSCoder) {
        super.init(coder: coder)
        registerForDraggedTypes([.fileURL])
    }

    override var acceptsFirstResponder: Bool { true }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        window?.makeFirstResponder(self)
    }

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        if let existing = trackingArea {
            removeTrackingArea(existing)
        }
        let area = NSTrackingArea(
            rect: bounds,
            options: [.activeInKeyWindow, .mouseMoved, .inVisibleRect],
            owner: self,
            userInfo: nil
        )
        addTrackingArea(area)
        trackingArea = area
    }

    // MARK: - Drag & Drop (Mac Finder -> Samsung DeX /sdcard/Download/)

    override func draggingEntered(_ sender: NSDraggingInfo) -> NSDragOperation {
        guard hasFileURLs(in: sender.draggingPasteboard) else { return [] }
        onDragHoverChanged?(true)
        return .copy
    }

    override func draggingExited(_ sender: NSDraggingInfo?) {
        onDragHoverChanged?(false)
    }

    override func draggingEnded(_ sender: NSDraggingInfo) {
        onDragHoverChanged?(false)
    }

    override func performDragOperation(_ sender: NSDraggingInfo) -> Bool {
        onDragHoverChanged?(false)
        let urls = extractFileURLs(from: sender.draggingPasteboard)
        guard !urls.isEmpty else { return false }
        onDropFiles?(urls)
        return true
    }

    private func hasFileURLs(in pasteboard: NSPasteboard) -> Bool {
        pasteboard.canReadObject(forClasses: [NSURL.self], options: [.urlReadingFileURLsOnly: true])
    }

    private func extractFileURLs(from pasteboard: NSPasteboard) -> [URL] {
        let objects = pasteboard.readObjects(forClasses: [NSURL.self], options: [.urlReadingFileURLsOnly: true])
        return (objects as? [URL]) ?? []
    }

    // MARK: - Mouse & Trackpad

    private func normalizedPoint(for event: NSEvent) -> (Float, Float) {
        let pt = convert(event.locationInWindow, from: nil)
        let w = max(1.0, bounds.width)
        let h = max(1.0, bounds.height)
        let nx = Float(max(0.0, min(1.0, pt.x / w)))
        // Flip Y from macOS bottom-left to Android top-left
        let ny = Float(max(0.0, min(1.0, 1.0 - (pt.y / h))))
        return (nx, ny)
    }

    override func mouseMoved(with event: NSEvent) {
        let (x, y) = normalizedPoint(for: event)
        onMouse?(MouseEventMessage(action: .move, buttons: pressedButtons, x: x, y: y))
    }

    override func mouseDown(with event: NSEvent) {
        window?.makeFirstResponder(self)
        pressedButtons.insert(.primary)
        let (x, y) = normalizedPoint(for: event)
        onMouse?(MouseEventMessage(action: .down, buttons: pressedButtons, x: x, y: y))
    }

    override func mouseDragged(with event: NSEvent) {
        let (x, y) = normalizedPoint(for: event)
        onMouse?(MouseEventMessage(action: .move, buttons: pressedButtons, x: x, y: y))
    }

    override func mouseUp(with event: NSEvent) {
        pressedButtons.remove(.primary)
        let (x, y) = normalizedPoint(for: event)
        onMouse?(MouseEventMessage(action: .up, buttons: pressedButtons, x: x, y: y))
    }

    override func rightMouseDown(with event: NSEvent) {
        window?.makeFirstResponder(self)
        pressedButtons.insert(.secondary)
        let (x, y) = normalizedPoint(for: event)
        onMouse?(MouseEventMessage(action: .down, buttons: pressedButtons, x: x, y: y))
    }

    override func rightMouseDragged(with event: NSEvent) {
        let (x, y) = normalizedPoint(for: event)
        onMouse?(MouseEventMessage(action: .move, buttons: pressedButtons, x: x, y: y))
    }

    override func rightMouseUp(with event: NSEvent) {
        pressedButtons.remove(.secondary)
        let (x, y) = normalizedPoint(for: event)
        onMouse?(MouseEventMessage(action: .up, buttons: pressedButtons, x: x, y: y))
    }

    override func otherMouseDown(with event: NSEvent) {
        pressedButtons.insert(.middle)
        let (x, y) = normalizedPoint(for: event)
        onMouse?(MouseEventMessage(action: .down, buttons: pressedButtons, x: x, y: y))
    }

    override func otherMouseUp(with event: NSEvent) {
        pressedButtons.remove(.middle)
        let (x, y) = normalizedPoint(for: event)
        onMouse?(MouseEventMessage(action: .up, buttons: pressedButtons, x: x, y: y))
    }

    override func scrollWheel(with event: NSEvent) {
        let (x, y) = normalizedPoint(for: event)
        let scale: Float = event.hasPreciseScrollingDeltas ? 0.15 : 1.0
        let dx = Float(event.scrollingDeltaX) * scale
        let dy = Float(event.scrollingDeltaY) * scale
        onMouse?(MouseEventMessage(action: .scroll, buttons: pressedButtons, x: x, y: y, scrollX: dx, scrollY: dy))
    }

    // MARK: - Keyboard & Command Key Forwarding

    /// Intercepts macOS Command shortcuts (Cmd+C, Cmd+V, Cmd+X, Cmd+A, Cmd+Z, Cmd+W, Cmd+T, Cmd+Arrows, etc.)
    /// so macOS does not swallow them and they execute inside Samsung DeX instead.
    override func performKeyEquivalent(with event: NSEvent) -> Bool {
        guard window?.firstResponder === self else {
            return super.performKeyEquivalent(with: event)
        }

        let flags = event.modifierFlags.intersection(.deviceIndependentFlagsMask)
        let keyCode = Int(event.keyCode)

        // Keep macOS native Quit (Cmd+Q) and Fullscreen (Ctrl+Cmd+F)
        if flags == .command && keyCode == kVK_ANSI_Q {
            return super.performKeyEquivalent(with: event)
        }
        if flags == [.control, .command] && keyCode == kVK_ANSI_F {
            return super.performKeyEquivalent(with: event)
        }

        // Intercept Cmd+V: sync Mac clipboard -> Android IClipboard first, then inject Ctrl+V!
        if flags == .command && keyCode == kVK_ANSI_V {
            onPasteFromMac?()
            return true
        }

        guard flags.contains(.command) || flags.contains(.control) else {
            return super.performKeyEquivalent(with: event)
        }

        guard let androidKey = KeyCodeMapper.mapKeyCode(event.keyCode) else {
            return super.performKeyEquivalent(with: event)
        }

        // For window tiling / DeX Meta shortcuts (Cmd+Arrows, Cmd+Space, Cmd+D, Cmd+Enter), send META_META_ON
        let isDeXSystemShortcut = (keyCode == kVK_LeftArrow || keyCode == kVK_RightArrow ||
                                   keyCode == kVK_UpArrow || keyCode == kVK_DownArrow ||
                                   keyCode == kVK_Space || keyCode == kVK_Return)
        let useCtrlMapping = mapCommandToCtrl && !isDeXSystemShortcut
        let meta = KeyCodeMapper.mapModifiers(flags, mapCommandToCtrl: useCtrlMapping)

        onKeyboard?(KeyboardEventMessage(action: .down, androidKeyCode: androidKey, metaState: meta, repeatCount: 0))
        onKeyboard?(KeyboardEventMessage(action: .up, androidKeyCode: androidKey, metaState: meta, repeatCount: 0))
        return true
    }

    /// Forwards standalone modifier presses (especially Command -> KEYCODE_META_LEFT to open DeX App Drawer).
    override func flagsChanged(with event: NSEvent) {
        let current = event.modifierFlags.intersection(.deviceIndependentFlagsMask)
        let changed = current.symmetricDifference(lastModifierFlags)
        lastModifierFlags = current

        let modifierPairs: [(NSEvent.ModifierFlags, Int32)] = [
            (.command, 117), // KEYCODE_META_LEFT (Samsung DeX Start / Search key)
            (.shift, 59),    // KEYCODE_SHIFT_LEFT
            (.control, 113), // KEYCODE_CTRL_LEFT
            (.option, 57)    // KEYCODE_ALT_LEFT
        ]

        let meta = KeyCodeMapper.mapModifiers(current, mapCommandToCtrl: false)
        for (flag, androidKey) in modifierPairs where changed.contains(flag) {
            let isDown = current.contains(flag)
            onKeyboard?(KeyboardEventMessage(
                action: isDown ? .down : .up,
                androidKeyCode: androidKey,
                metaState: meta,
                repeatCount: 0
            ))
        }
    }

    override func keyDown(with event: NSEvent) {
        guard let androidKey = KeyCodeMapper.mapKeyCode(event.keyCode) else { return }
        let meta = KeyCodeMapper.mapModifiers(event.modifierFlags, mapCommandToCtrl: mapCommandToCtrl)
        let repeatCount: UInt16 = event.isARepeat ? 1 : 0
        onKeyboard?(KeyboardEventMessage(action: .down, androidKeyCode: androidKey, metaState: meta, repeatCount: repeatCount))
    }

    override func keyUp(with event: NSEvent) {
        guard let androidKey = KeyCodeMapper.mapKeyCode(event.keyCode) else { return }
        let meta = KeyCodeMapper.mapModifiers(event.modifierFlags, mapCommandToCtrl: mapCommandToCtrl)
        onKeyboard?(KeyboardEventMessage(action: .up, androidKeyCode: androidKey, metaState: meta, repeatCount: 0))
    }
}
