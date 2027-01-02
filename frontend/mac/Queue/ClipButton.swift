import Backend
import Shared
import SwiftUI

/// Hovering a bar also highlights its progress and the matching queue row.
struct ClipButton: View {
    let box: ClipBox
    let showNow: Bool
    @Binding var hovered: String?
    let inspect: (String) -> Void
    let act: Act

    private var clip: Clip { box.clip }
    private var kind: ClipBox.Kind { box.kind }
    private var hue: Color { Palette.hue(clip.hue) }
    private var ink: Color { hue.on(.white, 0.46) }
    private var highlighted: Bool { clip.picked || hovered == clip.entry }
    private var paint: ClipPaint { ClipPaint(box: box, showNow: showNow, highlighted: highlighted) }

    var body: some View {
        let rect = box.frame
        button {
            ZStack {
                paint.background
                if box.showsNumber { labels }
            }
            .frame(width: rect.width, height: rect.height)
            .clipShape(paint.shape)
            .overlay(paint.shape.strokeBorder(paint.border, style: .init(lineWidth: highlighted ? 2 : 1,
                                                                   dash: kind == .next ? [4, 3] : [])))
            .contentShape(.rect)
        }
        .offset(x: rect.minX, y: rect.minY)
        .zIndex(highlighted ? 1 : 0)
    }

    private func button<Content: View>(@ViewBuilder label: () -> Content) -> some View {
        Button(action: { act(.open(id: clip.job)) }, label: label)
            .buttonStyle(.plain)
            .contextMenu {
                JobMenu(title: clip.job, controls: clip.menu, inspect: { inspect(clip.job) }, act: act)
            }
            .onHover { inside in
                if inside { hovered = clip.entry }
                else if hovered == clip.entry { hovered = nil }
            }
            .help(clip.about)
            .accessibilityLabel(clip.about)
            .accessibilityHint(clip.picked ? "Hide preview" : "Preview in the queue")
            .accessibilityAddTraits(clip.picked ? .isSelected : [])
    }

    private var number: some View {
        Text(box.text).font(.system(size: box.fontSize, weight: .semibold).monospacedDigit())
            .foregroundStyle(ink).fixedSize()
    }

    @ViewBuilder private var labels: some View {
        if box.rotated {
            number.rotationEffect(.degrees(-90))
        } else if kind == .progress || box.frame.width < box.textWidth + 72 {
            number
        } else {
            HStack(spacing: 5) {
                number
                if let full = clip.names.first, full.hasPrefix(box.text + " · ") {
                    Text(String(full.dropFirst(box.text.count + 3))).lineLimit(1)
                        .font(.system(size: 13)).foregroundStyle(Palette.text)
                }
                Spacer(minLength: 0)
                if box.frame.width > 225 { Text(clip.cores).font(.system(size: 12)).fixedSize() }
                if kind == .next { PriorityMark(clip.priorityHue) }
            }
            .padding(.horizontal, 6)
        }
    }
}

private struct ClipPaint {
    let box: ClipBox
    let showNow: Bool
    let highlighted: Bool
    private var clip: Clip { box.clip }
    private var kind: ClipBox.Kind { box.kind }
    private var hue: Color { Palette.hue(clip.hue) }
    var shape: UnevenRoundedRectangle {
        let leading: CGFloat = showNow && kind == .progress ? 0 : 3
        let trailing: CGFloat = showNow && kind == .history && clip.look == .running ? 0 : 3
        return UnevenRoundedRectangle(topLeadingRadius: leading, bottomLeadingRadius: leading,
                                      bottomTrailingRadius: trailing, topTrailingRadius: trailing)
    }

    var background: Color {
        if kind == .progress { return hue.on(Palette.panel, 0.14) }
        if kind == .next { return hue.on(Palette.page, 0.09) }
        return switch clip.look {
        case .failed: Color(hex: 0x5a1d25)
        case .stopped: Color(hex: 0x232a35)
        default: hue.on(Palette.panel, clip.look == .running ? 0.22 : 0.11)
        }
    }

    var border: Color {
        if highlighted { return .white }
        if clip.warned { return Palette.warn }
        if kind == .next { return hue.on(.white, 0.77) }
        return switch clip.look {
        case .failed: Color(hex: 0xb8464f)
        case .stopped: clip.look.color
        default: hue
        }
    }
}

/// Keep text, controls and the two fixed columns native. A dense lane has one drawing
/// surface for its unlabelled intervals, with the same shapes and menu as the buttons.
struct RunClips: View {
    let boxes: [ClipBox]
    let showNow: Bool
    @Binding var hovered: String?
    let inspect: (String) -> Void
    let act: Act

    var body: some View {
        // Preserve native Tab order and per-run accessibility actions when requested by macOS.
        let native = NSApp.isFullKeyboardAccessEnabled || NSWorkspace.shared.isVoiceOverEnabled
        let small = native ? [] : boxes.filter(\.compact)
        if !small.isEmpty {
            CompactRuns(boxes: small, showNow: showNow, hovered: $hovered, inspect: inspect, act: act)
        }
        ForEach(native ? boxes : boxes.filter { !$0.compact }) { box in
            ClipButton(box: box, showNow: showNow, hovered: $hovered, inspect: inspect, act: act)
        }
    }
}

private extension ClipBox {
    var compact: Bool { kind == .history && !showsNumber }
}

private struct RunTargets: Shape {
    let frames: [CGRect]

    func path(in rect: CGRect) -> Path {
        var path = Path()
        path.addRects(frames)
        return path
    }
}

private struct CompactRuns: View {
    let boxes: [ClipBox]
    let showNow: Bool
    @Binding var hovered: String?
    let inspect: (String) -> Void
    let act: Act
    @State private var pointer: CGPoint?

    private struct Tile: Hashable {
        let size: CGSize
        let width: CGFloat
        let squareEnd: Bool
    }

    private func hit(_ point: CGPoint?) -> Clip? {
        guard let point else { return nil }
        return boxes.last { $0.frame.contains(point) }?.clip
    }

    var body: some View {
        let target = hit(pointer)
        let lit = hovered
        Canvas { context, _ in
            var paths: [Tile: (Path, Path)] = [:]
            // Match the native buttons' z-order when minimum-width runs overlap.
            for raised in [false, true] {
                for box in boxes where (box.clip.picked || box.clip.entry == lit) == raised {
                    let paint = ClipPaint(box: box, showNow: showNow, highlighted: raised)
                    let width: CGFloat = raised ? 2 : 1
                    let tile = Tile(size: box.frame.size, width: width, squareEnd: showNow && box.clip.look == .running)
                    if paths[tile] == nil {
                        let rect = CGRect(origin: .zero, size: tile.size)
                        paths[tile] = (paint.shape.path(in: rect), paint.shape.inset(by: width / 2).path(in: rect))
                    }
                    if let (fill, stroke) = paths[tile] {
                        let origin = box.frame.origin
                        context.fill(fill.offsetBy(dx: origin.x, dy: origin.y), with: .color(paint.background))
                        context.stroke(stroke.offsetBy(dx: origin.x, dy: origin.y), with: .color(paint.border), lineWidth: width)
                    }
                }
            }
        }
        .contentShape(RunTargets(frames: boxes.map(\.frame)))
        .onTapGesture { point in
            if let clip = hit(point) { act(.open(id: clip.job)) }
        }
        .onContinuousHover { phase in
            if case .active(let point) = phase {
                pointer = point
                hovered = hit(point)?.entry
            } else {
                if hovered == target?.entry { hovered = nil }
                pointer = nil
            }
        }
        .onChange(of: target?.entry) { old, new in
            if pointer != nil, hovered == old { hovered = new }
        }
        .help(target?.about ?? "")
        .contextMenu {
            if let target {
                JobMenu(title: target.job, controls: target.menu, inspect: { inspect(target.job) }, act: act)
            }
        }
        .accessibilityChildren {
            ForEach(boxes) { box in
                ClipButton(box: box, showNow: showNow, hovered: $hovered, inspect: inspect, act: act)
            }
        }
    }
}
