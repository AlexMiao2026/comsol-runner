#if DEBUG
import SwiftUI
import Backend

/// --example --capture-example <new folder> saves only this app's own window content.
@MainActor
final class ExampleCapture {
    static func requested() -> ExampleCapture? {
        let args = CommandLine.arguments
        guard let flag = args.firstIndex(of: "--capture-example") else { return nil }
        guard args.contains("--example"), args.indices.contains(flag + 1) else {
            fail("Use --example --capture-example <new folder>.")
        }
        NSApplication.shared.setActivationPolicy(.accessory)
        return ExampleCapture(folder: URL(filePath: args[flag + 1], directoryHint: .isDirectory))
    }

    private static func fail(_ reason: String) -> Never {
        FileHandle.standardError.write(Data((reason + "\n").utf8))
        exit(1)
    }

    private let folder: URL
    private let window: NSWindow
    private let model = Model()
    private let pages: [PageName] = [.queue, .jobs, .projects, .files, .settings]
    private let sizes = [CGSize(width: 1440, height: 900), CGSize(width: 960, height: 600)]
    private var index = 0
    private var drawing = false

    private init(folder: URL) {
        self.folder = folder
        window = NSWindow(contentRect: CGRect(origin: .zero, size: sizes[0]), styleMask: [.titled, .resizable],
                          backing: .buffered, defer: false)
        do {
            try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: false)
        } catch {
            Self.fail(error.localizedDescription)
        }
        DispatchQueue.main.asyncAfter(deadline: .now() + 25) {
            self.window.close()
            Self.fail("Example capture timed out.")
        }
    }

    func run() {
        model.capture = self
        window.isReleasedWhenClosed = false
        window.isRestorable = false
        window.contentView = NSHostingView(rootView: RunnerContent(model: model))
        window.orderOut(nil)
        NSApplication.shared.run()
    }

    func received(_ view: WindowView) {
        guard !drawing, view.example, view.page != nil,
              view.tabs.contains(where: { $0.page == pages[index % pages.count] && $0.choice.picked }) else { return }
        drawing = true
        window.setContentSize(sizes[index / pages.count])
        // Allow SwiftUI to lay out the new page and Rust to return the axis for its new width.
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.5) { self.writePage() }
    }

    private func writePage() {
        guard let content = window.contentView else { Self.fail("Missing window content.") }
        content.layoutSubtreeIfNeeded()
        let size = sizes[index / pages.count]
        let page = pages[index % pages.count]
        guard content.bounds.size == size,
              let bitmap = content.bitmapImageRepForCachingDisplay(in: content.bounds) else {
            Self.fail("Expected \(size), got \(content.bounds.size).")
        }
        content.cacheDisplay(in: content.bounds, to: bitmap)
        guard let png = bitmap.representation(using: .png, properties: [:]) else { Self.fail("Cannot encode PNG.") }
        let file = folder.appending(path: "\(page)-\(Int(size.width)).png")
        do {
            try png.write(to: file, options: .withoutOverwriting)
            print(file.lastPathComponent)
        } catch {
            Self.fail(error.localizedDescription)
        }
        index += 1
        if index == sizes.count * pages.count {
            window.close()
            NSApplication.shared.terminate(nil)
            return
        }
        drawing = false
        model.send(.show(page: pages[index % pages.count]))
    }
}
#endif
