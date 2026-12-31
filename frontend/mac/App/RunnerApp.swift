import Backend
import SwiftUI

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
            .onReceive(NotificationCenter.default.publisher(for: NSMenu.didBeginTrackingNotification)) { _ in
                model.beginMenu()
            }
            .onReceive(NotificationCenter.default.publisher(for: NSMenu.didEndTrackingNotification)) { _ in
                DispatchQueue.main.async { model.endMenu() }
            }
    }
}

@MainActor @Observable
final class Model {
    private(set) var view: WindowView?
    @ObservationIgnored private var runner: Runner?

    @ObservationIgnored private var visible = false
    @ObservationIgnored private var menuDepth = 0
    @ObservationIgnored private var latest: WindowView?
    #if DEBUG
    @ObservationIgnored weak var capture: ExampleCapture?
    #endif

    init() {
        let drawing = Screen { [weak self] incoming in
            guard let self else { return }
            var view = incoming
            if case .queue(var queue) = view.page, queue.reuseLists,
               case .queue(let previous) = (latest ?? self.view)?.page {
                queue.choices = previous.choices
                queue.rows = previous.rows
                queue.finished = previous.finished
                view.page = .queue(queue)
            }
            #if DEBUG
            if let capture {
                self.view = view
                capture.received(view)
                return
            }
            #endif
            if visible && menuDepth == 0 { self.view = view } else { latest = view }
        } status: { [weak self] title, clock, free, sidebar in
            guard let self, var current = self.view, case .files(var files) = current.page else { return }
            current.title = title
            current.clock = clock
            current.sidebar = sidebar
            files.free = free
            current.page = .files(files)
            view = current
        }
        runner = Runner(example: CommandLine.arguments.contains("--example"), drawing: drawing)
    }

    func watch(_ window: NSWindow?) {
        visible = window?.occlusionState.contains(.visible) == true
        runner?.setVisible(visible: visible)
        showLatest()
    }

    // Keep SwiftUI from rebinding native menu actions while AppKit tracks a choice.
    func beginMenu() {
        switch view?.page {
        case .queue, .jobs: menuDepth += 1
        default: break
        }
    }

    func endMenu() {
        guard menuDepth > 0 else { return }
        menuDepth -= 1
        showLatest()
    }

    private func showLatest() {
        if visible, menuDepth == 0, let latest {
            self.latest = nil
            view = latest
        }
    }

    func send(_ intent: Intent) {
        runner?.send(intent: intent)
    }
}

/// Deliver views in order on the main thread.
final class Screen: Drawing {
    private let draw: @MainActor (WindowView) -> Void

    private let status: @MainActor (String, String, String, Sidebar) -> Void

    init(draw: @escaping @MainActor (WindowView) -> Void,
         status: @escaping @MainActor (String, String, String, Sidebar) -> Void) {
        self.draw = draw
        self.status = status
    }

    func filesStatus(title: String, clock: String, free: String, sidebar: Sidebar) {
        DispatchQueue.main.async {
            MainActor.assumeIsolated { self.status(title, clock, free, sidebar) }
        }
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
