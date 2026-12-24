import AppKit
import Backend
import SwiftUI

/// Capture gestures only on the shared ruler. Scrolling over the lanes still moves the list.
struct TimeRulerInput: NSViewRepresentable {
    let act: Act

    func makeNSView(context: Context) -> Ruler {
        let ruler = Ruler()
        ruler.act = act
        ruler.addGestureRecognizer(NSClickGestureRecognizer(target: ruler, action: #selector(Ruler.clicked(_:))))
        return ruler
    }

    func updateNSView(_ ruler: Ruler, context: Context) {
        ruler.act = act
    }

    final class Ruler: NSView {
        var act: Act?
        private var scroll: CGFloat = 0
        private var pinch: CGFloat = 0

        @objc func clicked(_ click: NSClickGestureRecognizer) {
            if bounds.width > 0 {
                act?(.focus(at: position(click.location(in: self))))
            }
        }

        override func scrollWheel(with event: NSEvent) {
            guard event.modifierFlags.intersection([.control, .command]).isEmpty,
                  abs(event.scrollingDeltaY) > abs(event.scrollingDeltaX) else {
                super.scrollWheel(with: event)
                return
            }
            // Ignore trackpad momentum and combine small deltas into one zoom step.
            guard event.momentumPhase.isEmpty else { return }
            if event.hasPreciseScrollingDeltas {
                if event.phase.contains(.began) { scroll = 0 }
                scroll += event.scrollingDeltaY
                guard abs(scroll) >= 40 else { return }
                zoom(event, inward: scroll > 0)
                scroll = 0
            } else {
                zoom(event, inward: event.scrollingDeltaY > 0)
            }
        }

        override func magnify(with event: NSEvent) {
            if event.phase.contains(.began) { pinch = 0 }
            pinch += event.magnification
            guard abs(pinch) >= 0.15 else { return }
            zoom(event, inward: pinch > 0)
            pinch = 0
        }

        private func zoom(_ event: NSEvent, inward: Bool) {
            guard bounds.width > 0 else { return }
            let point = convert(event.locationInWindow, from: nil)
            act?(.zoom(at: position(point), inward: inward))
        }

        private func position(_ point: CGPoint) -> Double {
            Double(min(1, max(0, (point.x - bounds.minX) / bounds.width)))
        }
    }
}
