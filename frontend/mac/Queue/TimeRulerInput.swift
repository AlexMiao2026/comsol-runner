import AppKit
import SwiftUI

/// Observe the chart without taking clicks, hover or focus away from its controls.
struct TimeRulerInput: NSViewRepresentable {
    let zoom: (CGFloat, Bool) -> Void
    let scrollLanes: (CGFloat) -> Bool

    func makeNSView(context: Context) -> Chart { Chart() }

    func updateNSView(_ chart: Chart, context: Context) {
        chart.input = self
    }

    static func dismantleNSView(_ chart: Chart, coordinator: ()) {
        chart.stopMonitoring()
    }

    final class Chart: NSView {
        var input: TimeRulerInput?
        private var monitor: Any?
        private var scroll: CGFloat = 0
        private var pinch: CGFloat = 0

        override func hitTest(_ point: NSPoint) -> NSView? { nil }

        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            stopMonitoring()
            guard window != nil else { return }
            monitor = NSEvent.addLocalMonitorForEvents(matching: [.scrollWheel, .magnify]) { [weak self] event in
                self?.consume(event) == true ? nil : event
            }
        }

        func stopMonitoring() {
            if let monitor { NSEvent.removeMonitor(monitor) }
            monitor = nil
        }

        private func consume(_ event: NSEvent) -> Bool {
            guard let input, let window, event.window === window, !isHiddenOrHasHiddenAncestor,
                  event.modifierFlags.intersection([.control, .command, .option]).isEmpty else { return false }
            let point = convert(event.locationInWindow, from: nil)
            guard visibleRect.contains(point) else { return false }
            if event.modifierFlags.contains(.shift) {
                // macOS turns Shift + mouse wheel into horizontal movement.
                guard event.type == .scrollWheel, event.scrollingDeltaY == 0 else { return false }
                return input.scrollLanes(event.scrollingDeltaX * (event.hasPreciseScrollingDeltas ? 1 : 20))
            }
            if event.type == .magnify {
                if event.phase.contains(.began) { pinch = 0 }
                pinch += event.magnification
                if abs(pinch) >= 0.15 {
                    input.zoom(point.x, pinch > 0)
                    pinch = 0
                }
                return true
            }
            // Ignore trackpad momentum and combine small deltas into one zoom step.
            guard abs(event.scrollingDeltaY) > abs(event.scrollingDeltaX) else { return false }
            guard event.momentumPhase.isEmpty else { return true }
            if event.hasPreciseScrollingDeltas {
                if event.phase.contains(.began) || scroll * event.scrollingDeltaY < 0 { scroll = 0 }
                scroll += event.scrollingDeltaY
                guard abs(scroll) >= 40 else { return true }
                input.zoom(point.x, scroll > 0)
                scroll = 0
            } else {
                input.zoom(point.x, event.scrollingDeltaY > 0)
            }
            return true
        }
    }
}
