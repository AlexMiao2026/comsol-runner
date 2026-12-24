import Backend
import Shared
import SwiftUI

enum Hit: Equatable {
    case handle(String)
    case row(String)
    case list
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

    func aim(_ event: DragGesture.Value, in regions: [Region]) -> Aim? {
        let point = event.location
        guard let list = regions.first(where: { $0.hit == .list })?.box, list.contains(point) else { return nil }
        let rows = regions.filter { item in
            guard case .row(let other) = item.hit else { return false }
            return other != id && list.intersects(item.box)
        }.sorted { $0.box.minY < $1.box.minY }
        let next = rows.first { point.y < $0.box.midY }
        guard let spot = next ?? rows.last, case .row(let other) = spot.hit else { return nil }
        let after = next == nil
        return Aim(intent: .dragRow(id: id, anchor: other, after: after), line: after ? spot.box.maxY : spot.box.minY)
    }
}

struct QueueMove: ViewModifier {
    let preview: QueuePreview?
    let act: Act
    @Binding var moving: Bool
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
            .onPreferenceChange(Regions.self) { regions = $0 }
            .simultaneousGesture(
                DragGesture(minimumDistance: 5, coordinateSpace: .named("queue"))
                    .updating($tracking) { _, state, _ in state = true }
                    .onChanged { event in
                        if !started {
                            started = true
                            grab = Grab(event.startLocation, in: regions)
                            moving = grab != nil
                        }
                        guard let grab else { return }
                        point = event.location
                        let next = grab.aim(event, in: regions)
                        if aim?.intent != next?.intent { act(next?.intent ?? .cancelDrag) }
                        aim = next
                    }
                    .onEnded { event in
                        guard let grab else { return }
                        let last = grab.aim(event, in: regions)
                        // A new target clears the previous result in Rust before Drop can see it.
                        if let last, last.intent != aim?.intent { act(last.intent) }
                        finish(commit: last != nil && preview?.ready == true)
                    }
            )
            .onChange(of: tracking) {
                if !tracking { finish(commit: false); started = false }
            }
            .onExitCommand { finish(commit: false) }
            .onDisappear { finish(commit: false) }
            .onChange(of: phase) { if phase != .active { finish(commit: false) } }
            .overlay {
                if let aim {
                    GeometryReader { area in
                        Palette.accent.frame(height: 2).offset(y: aim.line - 1)
                        if let preview {
                            VStack(alignment: .leading, spacing: 5) {
                                Text(preview.title).font(.strong)
                                Text(preview.text).foregroundStyle(preview.bad ? Palette.bad : Palette.text)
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

    private func finish(commit: Bool) {
        guard grab != nil else { return }
        grab = nil
        aim = nil
        act(commit ? .drop : .cancelDrag)
        // A short drag can also produce a tap from this same mouse-up.
        DispatchQueue.main.async { moving = false }
    }
}
