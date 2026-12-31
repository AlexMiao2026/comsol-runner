import Backend
import Shared
import SwiftUI

private extension EnvironmentValues {
    @Entry var movingJob = false
}

struct JobGrip: View {
    private struct Popup: Identifiable {
        let id: String
        let field: QueueField
        let expected: String
    }

    let row: Row
    let field: QueueField
    let act: Act
    @State private var menu: Popup?
    @Environment(\.movingJob) private var moving
    @FocusState private var focused: Bool

    private func openMenu() {
        menu = Popup(id: row.id, field: field, expected: row.controls.expected)
    }

    var body: some View {
        Canvas { context, _ in
            for x in [9, 15] {
                for y in [8, 14, 20] {
                    let dot = CGRect(x: CGFloat(x) - 1.5, y: CGFloat(y) - 1.5, width: 3, height: 3)
                    context.fill(Path(ellipseIn: dot), with: .color(focused ? Palette.text : Palette.dim))
                }
            }
        }
        .frame(width: 24, height: 28)
        .contentShape(.rect)
        .dragRegion(.handle(row.id))
        .focusable()
        .focused($focused)
        .onTapGesture {
            if !moving { focused = true; openMenu() }
        }
        .onKeyPress(keys: [.upArrow, .downArrow]) { key in
            act(.step(id: row.id, down: key.key == .downArrow))
            return .handled
        }
        .onKeyPress(keys: [.space, .return]) { _ in openMenu(); return .handled }
        .popover(item: $menu) { popup in
            VStack(alignment: .leading, spacing: 8) {
                PriorityActions(field: popup.field, id: popup.id, expected: popup.expected) { intent in
                    menu = nil
                    act(intent)
                }
            }
            .buttonStyle(.borderless)
            .padding(12)
            .frame(width: 240, alignment: .leading)
            .background(Palette.panel)
            .foregroundStyle(Palette.text)
        }
        .help("Drag or use the arrow keys to move. Click to set priority.")
        .accessibilityElement()
        .accessibilityAddTraits(.isButton)
        .accessibilityLabel("Move \(row.displayId) or set priority")
        .accessibilityValue(row.place.map { "Place \($0)" } ?? "")
        .accessibilityAction { openMenu() }
        .accessibilityAdjustableAction { direction in
            act(.step(id: row.id, down: direction == .increment))
        }
    }
}

enum Hit: Equatable {
    case handle(String)
    case row(String)
    case list
    case content
}

private struct Region: Equatable {
    let hit: Hit
    let box: CGRect
}

private struct Regions: PreferenceKey {
    static let defaultValue: [Region] = []
    static func reduce(value: inout [Region], nextValue: () -> [Region]) {
        value.append(contentsOf: nextValue())
    }
}

extension View {
    func dragRegion(_ hit: Hit?) -> some View {
        background {
            if let hit {
                GeometryReader { proxy in
                    Color.clear.preference(key: Regions.self, value: [Region(hit: hit, box: proxy.frame(in: .named("queue")))])
                }
            }
        }
    }
}

private struct Aim {
    let intent: QueueIntent
    let line: CGFloat

    func matches(_ preview: QueuePreview) -> Bool {
        intent == .dragRow(id: preview.id, anchor: preview.anchor, after: preview.after)
    }
}

private struct Grab {
    let id: String

    init?(_ point: CGPoint, in regions: [Region]) {
        let over = regions.filter { $0.box.contains(point) }
        guard over.contains(where: { $0.hit == .list }) else { return nil }
        for item in over {
            if case .handle(let id) = item.hit {
                self.id = id
                return
            }
        }
        return nil
    }

    func aim(_ point: CGPoint, in regions: [Region]) -> Aim? {
        guard let list = regions.first(where: { $0.hit == .list })?.box, list.contains(point) else { return nil }
        // Two sides of the same boundary can mean different priorities.
        for spot in regions where spot.box.contains(point) {
            guard case .row(let other) = spot.hit, other != id else { continue }
            let after = point.y >= spot.box.midY
            let line = after ? spot.box.maxY : spot.box.minY
            return Aim(intent: .dragRow(id: id, anchor: other, after: after),
                       line: min(list.maxY, max(list.minY, line)))
        }
        return nil
    }
}

struct QueueMove: ViewModifier {
    let preview: QueuePreview?
    let act: Act
    @Binding var moving: Bool
    @Binding var position: ScrollPosition
    @State private var regions: [Region] = []
    @State private var grab: Grab?
    @State private var aim: Aim?
    @State private var point = CGPoint.zero
    @State private var started = false
    @GestureState private var tracking = false
    @Environment(\.scenePhase) private var phase

    func body(content: Content) -> some View {
        content
            .coordinateSpace(name: "queue")
            .environment(\.movingJob, moving)
            .onPreferenceChange(Regions.self) { regions = $0 }
            .onChange(of: regions) { updateAim() }
            .simultaneousGesture(
                DragGesture(minimumDistance: 5, coordinateSpace: .named("queue"))
                    .updating($tracking) { _, state, _ in state = true }
                    .onChanged { event in
                        if !started {
                            started = true
                            grab = Grab(event.startLocation, in: regions)
                            moving = grab != nil
                        }
                        guard grab != nil else { return }
                        point = event.location
                        updateAim()
                    }
                    .onEnded { event in
                        guard let grab else { return }
                        let last = grab.aim(event.location, in: regions)
                        let accepted = preview.map { $0.ready && last?.matches($0) == true } ?? false
                        finish(commit: accepted && last?.intent == aim?.intent)
                    }
            )
            .onChange(of: tracking) {
                if !tracking { finish(commit: false); started = false }
            }
            .onExitCommand { finish(commit: false) }
            .onDisappear { finish(commit: false) }
            .onChange(of: phase) { if phase != .active { finish(commit: false) } }
            .overlay {
                if let offset = nextOffset {
                    TimelineView(.animation(minimumInterval: 1.0 / 60)) { frame in
                        Color.clear.onChange(of: frame.date) { position.scrollTo(y: offset) }
                    }
                    .allowsHitTesting(false)
                }
                if let aim {
                    GeometryReader { area in
                        Palette.accent.frame(height: 2).offset(y: aim.line - 1)
                        if let preview, aim.matches(preview) {
                            VStack(alignment: .leading, spacing: 5) {
                                Text(preview.title).font(.strong)
                                Text(preview.text).foregroundStyle(preview.bad ? Palette.bad : Palette.text)
                                if !preview.warning.isEmpty {
                                    Text(preview.warning).font(.small).foregroundStyle(Palette.warn)
                                }
                            }
                            .padding(10)
                            .frame(width: 275, alignment: .leading)
                            .background(Palette.raised, in: .rect(cornerRadius: 8))
                            .overlay(RoundedRectangle(cornerRadius: 8).strokeBorder(preview.ready ? Palette.accent : Palette.edge))
                            .shadow(radius: 6)
                            .offset(x: point.x + 300 < area.size.width ? point.x + 14 : point.x - 290,
                                    y: min(point.y + 14, area.size.height - 175))
                        }
                    }
                    .allowsHitTesting(false)
                }
            }
    }

    private func updateAim() {
        guard let grab else { return }
        let next = grab.aim(point, in: regions)
        if aim?.intent != next?.intent { act(next?.intent ?? .cancelDrag) }
        aim = next
    }

    /// Scroll only while a grip is held at an edge with more rows beyond it.
    private var nextOffset: CGFloat? {
        guard grab != nil, let list = regions.first(where: { $0.hit == .list })?.box,
              list.contains(point), let stack = regions.first(where: { $0.hit == .content })?.box
        else { return nil }
        let current = list.minY - stack.minY
        if point.y < list.minY + 16, current > 0 {
            return max(0, current - 5)
        }
        if point.y > list.maxY - 16, stack.maxY > list.maxY {
            return min(stack.height - list.height, current + 5)
        }
        return nil
    }

    private func finish(commit: Bool) {
        guard grab != nil else { return }
        grab = nil
        aim = nil
        act(commit ? .drop : .cancelDrag)
        // A short drag can also produce a tap from this same mouse-up.
        DispatchQueue.main.async { moving = false }
    }
}
