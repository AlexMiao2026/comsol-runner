import Backend
import SwiftUI

/// The window on a Mac. It draws what the pages in Rust say and passes on what the owner does.
@main @MainActor
enum Launch {
    static func main() {
        #if DEBUG
        if let capture = ExampleCapture.requested() {
            capture.run()
            return
        }
        #endif
        RunnerApp.main()
    }
}

struct RunnerApp: App {
    @State private var model = Model()

    var body: some Scene {
        Window("COMSOL runner", id: "main") {
            RunnerContent(model: model).background(WindowObserver(model: model))
        }
        .defaultSize(width: 1440, height: 900)
    }
}

struct RunnerContent: View {
    let model: Model

    var body: some View {
        WindowFrame(view: model.view, send: model.send)
            .frame(minWidth: 960, minHeight: 600)
            .preferredColorScheme(.dark)
    }
}

@MainActor @Observable
final class Model {
    private(set) var view: WindowView?
    @ObservationIgnored private var runner: Runner?

    @ObservationIgnored private var visible = false
    @ObservationIgnored private var latest: WindowView?
    #if DEBUG
    @ObservationIgnored weak var capture: ExampleCapture?
    #endif

    init() {
        let drawing = Screen { [weak self] view in
            guard let self else { return }
            #if DEBUG
            if let capture {
                self.view = view
                capture.received(view)
                return
            }
            #endif
            if visible { self.view = view } else { latest = view }
        }
        runner = Runner(example: CommandLine.arguments.contains("--example"), drawing: drawing)
    }

    func watch(_ window: NSWindow?) {
        visible = window?.occlusionState.contains(.visible) == true
        if visible, let latest {
            self.latest = nil
            view = latest
        }
    }

    func send(_ intent: Intent) {
        runner?.send(intent: intent)
    }
}

/// Takes the views to the main thread, in the order in which they come.
final class Screen: Drawing {
    private let draw: @MainActor (WindowView) -> Void

    init(draw: @escaping @MainActor (WindowView) -> Void) {
        self.draw = draw
    }

    func show(view: WindowView) {
        DispatchQueue.main.async {
            MainActor.assumeIsolated { self.draw(view) }
        }
    }
}

/// When the window is covered or minimized, keep only the newest view for its return.
private struct WindowObserver: NSViewRepresentable {
    let model: Model

    func makeNSView(context: Context) -> Probe {
        let probe = Probe()
        probe.model = model
        return probe
    }

    func updateNSView(_ nsView: Probe, context: Context) {}

    final class Probe: NSView {
        weak var model: Model?

        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            NotificationCenter.default.removeObserver(self)
            if let window {
                NotificationCenter.default.addObserver(
                    self, selector: #selector(changed(_:)), name: NSWindow.didChangeOcclusionStateNotification, object: window
                )
            }
            changed(nil)
        }

        @objc private func changed(_ notification: Notification?) {
            DispatchQueue.main.async { [weak self] in
                guard let self else { return }
                model?.watch(window)
            }
        }
    }
}
