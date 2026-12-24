import AppKit
import Backend

struct ClipBox: Identifiable {
    enum Kind { case history, progress, next }
    let clip: Clip
    let kind: Kind
    let frame: CGRect
    let text: String
    let textWidth: CGFloat
    var callout: CGRect?

    var id: String { clip.key }
    var rotated: Bool { frame.width < textWidth + 2 || frame.height < 11 }
}

/// Keep the measured start, duration and slot heights even when a label needs more room.
@MainActor
struct ClipLayout {
    var boxes: [ClipBox] = []
    var height: CGFloat

    init(_ lane: Lane, gaps: [Gap], history: CGFloat, progress: CGFloat, next: CGFloat, nextLeft: CGFloat) {
        let step = CGFloat(lane.minCore)
        let track = CGFloat(lane.rows) * step
        height = track
        let bands = gaps.map {
            CGRect(x: $0.left * history, y: 0, width: $0.width * history, height: track)
        }
        append(lane.clips, .history, step: step, left: 0, width: history, bands: bands)
        append(lane.progress, .progress, step: step, left: history, width: progress)
        if next > 0 { append(lane.nextUp, .next, step: step, left: nextLeft, width: next) }
    }

    private mutating func append(_ clips: [Clip], _ kind: ClipBox.Kind, step: CGFloat,
                                 left: CGFloat, width: CGFloat, bands: [CGRect] = []) {
        guard !clips.isEmpty, width > 0 else { return }
        let start = boxes.count
        let font = NSFont.monospacedDigitSystemFont(ofSize: 11, weight: .semibold)
        var occupied = bands
        for clip in clips {
            let length = max(3, width * clip.width)
            let x = left + min(width * clip.left, max(0, width - length))
            let frame = CGRect(x: x, y: CGFloat(clip.top) * step, width: length, height: CGFloat(clip.rows) * step - 1)
            let text = kind == .progress ? "\(clip.percent)%" : (clip.names.last ?? clip.job)
            let measured = ceil((text as NSString).size(withAttributes: [.font: font]).width)
            boxes.append(ClipBox(clip: clip, kind: kind, frame: frame, text: text, textWidth: measured))
            occupied.append(frame)
        }
        for index in start..<boxes.count {
            let box = boxes[index]
            guard box.rotated, box.frame.width < 11 || box.frame.height < box.textWidth + 2 else { continue }
            let label = Self.label(for: box, left: left, right: left + width, occupied: occupied)
            boxes[index].callout = label
            occupied.append(label)
            height = max(height, label.maxY)
        }
    }

    /// Find the nearest free interval. A full track can grow a row of labels below the slots.
    private static func label(for box: ClipBox, left: CGFloat, right: CGFloat, occupied: [CGRect]) -> CGRect {
        let width = min(box.textWidth + 6, right - left)
        let ideal = box.frame.midX - width / 2
        var y = max(0, box.frame.midY - 7)
        while true {
            let across = occupied.filter { $0.maxY + 1 > y && $0.minY < y + 15 }.sorted { $0.minX < $1.minX }
            var x = left
            var best: CGFloat?
            for end in 0...across.count {
                let limit = end < across.count ? across[end].minX - 2 : right
                if limit - x >= width {
                    let candidate = min(limit - width, max(x, ideal))
                    if best.map({ abs(candidate - ideal) < abs($0 - ideal) }) ?? true { best = candidate }
                }
                if end < across.count { x = max(x, across[end].maxX + 2) }
            }
            if let best { return CGRect(x: best, y: y, width: width, height: 14) }
            y = (across.map(\.maxY).min() ?? y + 14) + 1
        }
    }
}
