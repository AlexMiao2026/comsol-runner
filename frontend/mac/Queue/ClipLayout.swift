import AppKit
import Backend

struct ClipBox: Identifiable {
    enum Kind { case history, progress, next }
    let clip: Clip
    let kind: Kind
    let frame: CGRect
    let text: String
    let textWidth: CGFloat
    let fontSize: CGFloat
    let rotated: Bool

    var id: String { clip.key }
    var showsNumber: Bool { fontSize >= 11 }
}

/// Keep the measured start, duration and job rows even when a label needs more room.
@MainActor
struct ClipLayout {
    var boxes: [ClipBox] = []

    // The same labels recur at every scale. Keep the measured sizes, never the fit decision.
    private static let fonts = [CGFloat(13), 12, 11].map { NSFont.monospacedDigitSystemFont(ofSize: $0, weight: .semibold) }
    private final class Metrics {
        let labels: [CGSize]
        init(_ labels: [CGSize]) { self.labels = labels }
    }
    private static let sizes: NSCache<NSString, Metrics> = {
        let cache = NSCache<NSString, Metrics>()
        cache.countLimit = 8192
        return cache
    }()

    private static func measurements(_ text: NSString) -> [CGSize] {
        if let cached = sizes.object(forKey: text) { return cached.labels }
        let result = fonts.map { text.size(withAttributes: [.font: $0]) }
        sizes.setObject(Metrics(result), forKey: text)
        return result
    }

    init(_ lane: Lane, step: CGFloat, history: CGFloat, progress: CGFloat, next: CGFloat, nextLeft: CGFloat) {
        append(lane.clips, .history, step: step, left: 0, width: history)
        append(lane.progress, .progress, step: step, left: history, width: progress)
        if next > 0 { append(lane.nextUp, .next, step: step, left: nextLeft, width: next) }
    }

    private mutating func append(_ clips: [Clip], _ kind: ClipBox.Kind, step: CGFloat,
                                 left: CGFloat, width: CGFloat) {
        guard !clips.isEmpty, width > 0 else { return }
        for clip in clips {
            let length = max(3, (width * clip.width).rounded())
            let x = left + min((width * clip.left).rounded(), max(0, width - length))
            let frame = CGRect(x: x, y: CGFloat(clip.top) * step, width: length, height: CGFloat(clip.rows) * step - 3)
            let text = kind == .progress ? "\(clip.percent)%" : (clip.names.last ?? clip.job)
            var size: CGFloat = 0
            var measured: CGFloat = 0
            var rotated = false
            for (font, label) in zip(Self.fonts, Self.measurements(text as NSString)) {
                let horizontal = label.width + 4 <= length && label.height <= frame.height
                let vertical = label.width + 4 <= frame.height && label.height <= length
                if horizontal || vertical {
                    size = font.pointSize
                    measured = ceil(label.width)
                    rotated = !horizontal
                    break
                }
            }
            boxes.append(ClipBox(clip: clip, kind: kind, frame: frame, text: text,
                                 textWidth: measured, fontSize: size, rotated: rotated))
        }
    }
}
