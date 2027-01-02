import AppKit
import Backend
import Shared
import SwiftUI

/// Only the plots stretch. The ruler, labels and RAM strips keep their own sizes.
struct LaneSizes: Equatable {
    let machines: [String]
    let rows: [UInt32]
    let heights: [Int]
    private let minimum: [Int]
    private let budget: Int

    init(_ lanes: [Lane], available: CGFloat) {
        machines = lanes.map(\.id)
        rows = lanes.map(\.rows)
        minimum = lanes.map { Int($0.minHeight) }
        budget = max(lanes.reduce(80) { $0 + Int($1.defaultHeight) }, Int(available))
        let saved = lanes.map { Int($0.plotHeight) }
        heights = saved.reduce(0, +) > budget ? Self.scale(saved, minimum, budget) : saved
    }

    func displayed(_ preview: LanePreview?) -> [Int] {
        guard let preview, preview.start == self else { return heights }
        return preview.heights
    }

    func moved(_ index: Int, by delta: Int, linked: Bool = false) -> [Int] {
        let total = heights.reduce(0, +)
        if !linked {
            var next = heights
            next[index] = max(minimum[index], heights[index] + min(delta, budget - total))
            return next
        }
        if index == heights.count - 1 {
            return Self.scale(heights, minimum, max(minimum.reduce(0, +), min(budget, total + delta)))
        }
        var next = heights
        let room = heights[index + 1] - minimum[index + 1]
        let change = max(minimum[index] - heights[index], min(delta, room + budget - total))
        next[index] += change
        next[index + 1] -= min(change, room)
        return next
    }

    /// Pin short plots first. Round shared edges to keep the exact total.
    private static func scale(_ start: [Int], _ minimum: [Int], _ total: Int) -> [Int] {
        var result = minimum
        var remaining = total
        var free = Array(start.indices)
        while !free.isEmpty {
            let weight = free.reduce(0) { $0 + start[$1] }
            let pinned = free.filter { remaining * start[$0] < minimum[$0] * weight }
            if pinned.isEmpty {
                var prefix = 0, edge = 0
                for i in free {
                    prefix += start[i]
                    let end = (remaining * prefix + weight / 2) / weight
                    result[i] = end - edge
                    edge = end
                }
                break
            }
            for i in pinned { remaining -= minimum[i] }
            free.removeAll { pinned.contains($0) }
        }
        return result
    }
}

struct LanePreview {
    let start: LaneSizes
    let heights: [Int]
}

struct LaneDivider: View {
    let index: Int
    let name: String
    let sizes: LaneSizes
    @Binding var preview: LanePreview?
    let act: Act
    @State private var hovered = false
    @FocusState private var focused: Bool
    @GestureState private var dragging = false
    @State private var cancelled = false
    @State private var linked = false
    @Environment(\.scenePhase) private var phase

    var body: some View {
        let values = sizes.displayed(preview)
        ZStack {
            Palette.line.frame(height: 1)
            Capsule().fill(hovered || focused || dragging ? Palette.accent : Palette.edge)
                .frame(width: 32, height: 3)
        }
        .frame(height: 10)
        .contentShape(.rect)
        .focusable().focused($focused)
        .onHover { setHover($0) }
        .onTapGesture(count: 2) { act(.resizeLanes(heights: [])) }
        .onTapGesture { focused = true }
        .simultaneousGesture(
            DragGesture(minimumDistance: 1, coordinateSpace: .global)
                .updating($dragging) { _, state, _ in state = true }
                .onChanged { event in
                    guard !cancelled else { return }
                    focused = true
                    if preview == nil { linked = NSEvent.modifierFlags.contains(.shift) }
                    let next = sizes.moved(index, by: Int(event.translation.height.rounded()), linked: linked)
                    preview = LanePreview(start: sizes, heights: next)
                }
                .onEnded { event in
                    if !cancelled { adjust(Int(event.translation.height.rounded()), linked: linked) }
                }
        )
        .onChange(of: dragging) {
            if !dragging { preview = nil; cancelled = false }
        }
        .onChange(of: sizes) { cancel() }
        .onChange(of: phase) { if phase != .active { cancel() } }
        .onDisappear { cancel(); setHover(false) }
        .onExitCommand { cancel() }
        .onKeyPress(keys: [.upArrow, .downArrow, .home, .end]) { key in
            let step = key.key == .home ? -8192 : key.key == .end ? 8192 : key.key == .downArrow ? 8 : -8
            if !dragging { adjust(step, linked: key.modifiers.contains(.shift)) }
            return .handled
        }
        .accessibilityElement()
        .accessibilityLabel("\(name) height")
        .accessibilityValue("\(values[index]) pixels")
        .accessibilityAdjustableAction { adjust($0 == .increment ? 8 : -8) }
        .help("Drag or use the arrow keys to resize this computer. Hold Shift to resize together. Double-click to reset.")
    }

    private func setHover(_ inside: Bool) {
        guard inside != hovered else { return }
        hovered = inside
        if inside { NSCursor.rowResize.push() } else { NSCursor.pop() }
    }

    private func cancel() {
        guard dragging else { return }
        cancelled = true
        preview = nil
    }

    private func adjust(_ delta: Int, linked: Bool = false) {
        let next = sizes.moved(index, by: delta, linked: linked)
        guard next != sizes.heights else { return }
        let heights = zip(sizes.machines, next).map { LaneHeight(machine: $0, pixels: UInt32($1)) }
        act(.resizeLanes(heights: heights))
    }
}
