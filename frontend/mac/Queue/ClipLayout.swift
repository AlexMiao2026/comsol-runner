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

    init(_ lane: Lane, step: CGFloat, gaps: [Gap], history: CGFloat, progress: CGFloat, next: CGFloat, nextLeft: CGFloat) {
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
        let frames = occupied.map { LabelBox(x: $0.minX, y: $0.minY, w: $0.width, h: $0.height) }
        var widths = Array(repeating: 0.0, count: bands.count)
        for box in boxes[start...] {
            let outside = box.rotated && (box.frame.width < 11 || box.frame.height < box.textWidth + 2)
            widths.append(outside ? box.textWidth + 6 : 0)
        }
        guard widths.contains(where: { $0 > 0 }) else { return }
        let labels = placeLabels(boxes: frames, widths: widths, left: left, right: left + width, height: nil)
        for index in start..<boxes.count {
            guard let label = labels[bands.count + index - start] else { continue }
            boxes[index].callout = CGRect(x: label.x, y: label.y, width: label.w, height: label.h)
            height = max(height, label.y + label.h)
        }
    }
}
