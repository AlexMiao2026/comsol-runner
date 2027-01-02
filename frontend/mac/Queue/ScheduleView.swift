import Backend
import Shared
import SwiftUI

/// All computers use the same axis and scroll vertically as a unit.
struct ScheduleView: View {
    let schedule: Schedule
    let options: TimelineOptions
    @Binding var hovered: String?
    let width: CGFloat
    let available: CGFloat
    let inspect: (String) -> Void
    let act: Act
    let scrollLanes: (CGFloat) -> Bool
    @State private var ramColumn: Int?
    @State private var preview: LanePreview?
    @State private var detailHeight: CGFloat = 0

    private let axisHeight: CGFloat = 26
    private let labelWidth: CGFloat = 146
    private let labelGap: CGFloat = 14
    private let progressWidth: CGFloat = 48
    private var nextGap: CGFloat { options.showNext ? 14 : 0 }
    private var plotWidth: CGFloat { max(0, width - 40 - labelWidth - labelGap) }
    private var historyWidth: CGFloat { max(0, plotWidth - progressWidth - nextGap - nextWidth) }
    private var nextLeft: CGFloat { historyWidth + progressWidth + nextGap }
    private var nextWidth: CGFloat { options.showNext ? min(plotWidth * 0.2, 200) : 0 }
    private let zoomHelp = "Scroll or pinch to zoom. Drag left or right to move through time. Hold Shift to scroll vertically."

    private func fraction(_ x: CGFloat) -> Double {
        Double(min(1, max(0, x / max(1, historyWidth))))
    }

    var body: some View {
        let chrome = CGFloat(schedule.lanes.count) * (options.showRam ? 35 : 15)
        let sizes = LaneSizes(schedule.lanes, available: available - axisHeight - detailHeight - chrome - 5)
        let heights = sizes.displayed(preview)
        VStack(alignment: .leading, spacing: 0) {
            axis
            VStack(spacing: 0) {
                if !schedule.lanes.isEmpty { Palette.line.frame(height: 1).padding(.bottom, 4) }
                ForEach(Array(schedule.lanes.enumerated()), id: \.element.id) { index, lane in
                    computer(lane, step: CGFloat(heights[index]) / CGFloat(lane.rows))
                    LaneDivider(index: index, name: lane.name, sizes: sizes, preview: $preview, act: act)
                }
            }
            .overlay {
                Canvas { context, size in
                    let x = labelWidth + labelGap + historyWidth
                    var line = Path()
                    line.move(to: CGPoint(x: x, y: 0))
                    line.addLine(to: CGPoint(x: x, y: size.height))
                    context.stroke(line, with: .color(schedule.showNow ? Palette.text : Palette.dim),
                                   style: .init(lineWidth: 2, dash: schedule.showNow ? [] : [5, 3]))
                }
                .allowsHitTesting(false)
            }
            VStack(spacing: 0) {
                if !schedule.detail.isEmpty {
                    Text(schedule.detail).lineLimit(1).truncationMode(.middle)
                        .help(schedule.detail).textSelection(.enabled).padding(.vertical, 6)
                }
            }
            .onGeometryChange(for: CGFloat.self, of: \.size.height) { detailHeight = $0 }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .background {
            TimeRulerInput(zoom: { x, inward in
                act(.wheel(at: fraction(x - labelWidth - labelGap), inward: inward))
            }, scrollLanes: scrollLanes)
            .allowsHitTesting(false)
        }
    }

    private func computer(_ lane: Lane, step: CGFloat) -> some View {
        VStack(spacing: 4) {
            HStack(alignment: .top, spacing: 0) {
                title(lane, height: Int((step * CGFloat(lane.rows)).rounded()))
                    .frame(width: labelWidth, alignment: .topLeading).zIndex(1)
                HStack(alignment: .top, spacing: 0) {
                    Spacer().frame(width: labelGap)
                    track(lane, step: step)
                }
            }
            if options.showRam { ram(lane) }
        }
        .padding(.top, 2).padding(.bottom, 3)
    }

    private var axis: some View {
        HStack(spacing: 0) {
            Text("Computer").font(.small).foregroundStyle(Palette.dim)
                .frame(width: labelWidth + labelGap, alignment: .leading)
            ruler
            if options.showNext {
                Text("Next up").font(.small.weight(.semibold)).accessibilityAddTraits(.isHeader)
                    .padding(.leading, progressWidth + nextGap)
            }
        }
        .frame(height: axisHeight)
    }

    private var ruler: some View {
        ZStack(alignment: .topLeading) {
            Color.clear
                .onGeometryChange(for: CGFloat.self, of: \.size.width) { pixels in
                    act(.width(pixels: Double(pixels)))
                }
            ForEach(schedule.marks.filter { !$0.text.isEmpty }, id: \.at) { mark in
                Text(mark.text).font(.small.monospacedDigit()).fixedSize()
                    .foregroundStyle(mark.historyEnd ? Palette.text : Palette.dim)
                    .position(x: mark.historyEnd ? historyWidth - 110 : mark.at * historyWidth, y: 12)
            }
            Text(schedule.clock).font(.small.weight(.semibold).monospacedDigit())
                .foregroundStyle(Palette.page).fixedSize()
                .padding(.horizontal, 7).padding(.vertical, 1)
                .background(Palette.text, in: .rect(cornerRadius: 4))
                .position(x: historyWidth, y: 12)
        }
        .frame(width: historyWidth, height: axisHeight)
        .contentShape(.rect)
        .modifier(TimelinePan(width: historyWidth, act: act))
        .focusable()
        .onKeyPress(keys: [.leftArrow, .rightArrow, .end, "+", "=", "-"]) { key in
            guard key.modifiers.intersection([.command, .control, .option]).isEmpty else { return .ignored }
            switch key.key {
            case .end: act(.live)
            case .leftArrow, .rightArrow:
                act(.dragTimeline(start: 0.5, offset: key.key == .leftArrow ? 0.25 : -0.25))
            default: act(.wheel(at: 0.5, inward: key.key != "-"))
            }
            return .handled
        }
        .accessibilityElement()
        .accessibilityLabel("Time axis")
        .accessibilityAdjustableAction { act(.wheel(at: 0.5, inward: $0 == .increment)) }
        .help(zoomHelp)
    }

    private func ram(_ lane: Lane) -> some View {
        let sample = ramColumn.flatMap { lane.bars.indices.contains($0) ? lane.bars[$0].reading : nil } ?? lane.ram
        return HStack(spacing: 0) {
            Text("\(sample.label) \(sample.usage)")
                .lineLimit(1).frame(width: labelWidth + labelGap, alignment: .leading)
            MemoryStrip(bars: lane.bars, ramColumn: ramColumn).equatable()
            .frame(width: historyWidth, height: 16)
            .contentShape(.rect)
            .modifier(TimelinePan(width: historyWidth, act: act))
            .onContinuousHover { phase in
                if case .active(let point) = phase {
                    ramColumn = min(lane.bars.count - 1, Int(fraction(point.x) * Double(lane.bars.count)))
                } else { ramColumn = nil }
            }
            Text(sample.percent).bold().foregroundStyle(Palette.priorityMid).frame(width: progressWidth)
            if options.showNext, !sample.pressure.isEmpty {
                HStack(spacing: 5) {
                    Text("Pressure").foregroundStyle(Palette.dim)
                    Text("● \(sample.pressure)").bold().foregroundStyle(sample.tone.color)
                }
                .padding(.leading, nextGap)
            }
            Spacer(minLength: 0)
        }
        .font(.system(size: 12).monospacedDigit())
        .frame(height: 16)
        .help(sample.about)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(sample.about)
    }

    @ViewBuilder private func title(_ lane: Lane, height: Int) -> some View {
        if let id = lane.settings {
            Button { act(.openSettings(machine: id)) } label: {
                ComputerSummary(lane: lane, height: height).contentShape(.rect)
            }
            .buttonStyle(.plain)
            .accessibilityHint("Open \(lane.name) settings")
        } else {
            ComputerSummary(lane: lane, height: height)
        }
    }

    private func track(_ lane: Lane, step: CGFloat) -> some View {
        let height = CGFloat(lane.rows) * step
        let layout = ClipLayout(lane, step: step, history: historyWidth, progress: progressWidth,
                                next: nextWidth, nextLeft: nextLeft)
        return ZStack(alignment: .topLeading) {
            grid(lane, step: step).frame(height: height).help(zoomHelp)
            ForEach(schedule.gaps, id: \.left) { gap in
                IdleBand(gap: gap)
                    .frame(width: gap.width * historyWidth, height: height)
                    .offset(x: gap.left * historyWidth)
            }
            if !schedule.showNow {
                Stripes(ink: Palette.dim, spacing: 5)
                    .frame(width: 9, height: height).offset(x: historyWidth - 9)
                    .allowsHitTesting(false)
            }
            ForEach(layout.boxes) { box in
                ClipButton(box: box, showNow: schedule.showNow, hovered: $hovered, inspect: inspect, act: act)
            }
        }
        .frame(width: plotWidth, height: height, alignment: .topLeading)
        .clipped()
        .modifier(TimelinePan(width: historyWidth, act: act))
        .accessibilityElement(children: .contain)
        .accessibilityLabel("Runs on \(lane.name)")
    }

    private func grid(_ lane: Lane, step: CGFloat) -> some View {
        Canvas { context, size in
            let columns = [(CGFloat.zero, historyWidth), (historyWidth, progressWidth), (nextLeft, nextWidth)]
            for (x, width) in columns {
                let column = CGRect(x: x, y: 0, width: width, height: size.height)
                context.fill(Path(column), with: .color(x == 0 ? Palette.panel : Palette.raised))
                for row in stride(from: 1, through: Int(lane.rows), by: 1) {
                    let line = CGRect(x: x, y: CGFloat(row) * step - 1, width: width, height: 1)
                    context.fill(Path(line), with: .color(Color(hex: 0x283445)))
                }
            }
            for mark in schedule.marks where !mark.historyEnd {
                let line = CGRect(x: mark.at * historyWidth, y: 0, width: 1, height: size.height)
                context.fill(Path(line), with: .color(Color(hex: 0x263143)))
            }
        }
    }
}

private extension Mark {
    var historyEnd: Bool { at == 1 && !gone }
}

private struct Stripes: View {
    let ink: Color
    let spacing: CGFloat

    var body: some View {
        Canvas { context, size in
            var stripes = Path()
            for x in stride(from: -size.height, through: size.width, by: spacing) {
                stripes.move(to: CGPoint(x: x, y: size.height))
                stripes.addLine(to: CGPoint(x: x + size.height * 0.58, y: 0))
            }
            context.stroke(stripes, with: .color(ink))
        }
        .background(Palette.page)
        .clipped()
    }
}

private struct IdleBand: View {
    let gap: Gap

    var body: some View {
        Canvas { context, size in
            var edges = Path()
            for x in [0.5, size.width - 0.5] {
                edges.move(to: CGPoint(x: x, y: 0))
                edges.addLine(to: CGPoint(x: x, y: size.height))
            }
            context.stroke(edges, with: .color(Palette.edge), style: .init(dash: [3]))
            if size.width > 10, size.height > 18 {
                let label = size.width > 14 && size.height > 90 ? gap.label : "//"
                context.translateBy(x: size.width / 2, y: size.height / 2)
                context.rotate(by: .degrees(-90))
                context.draw(Text(label).font(.system(size: 11, weight: .semibold)), at: .zero)
            }
        }
        .background(Stripes(ink: Palette.raised, spacing: 7))
        .clipped()
        .accessibilityLabel(gap.about)
        .help(gap.about)
    }
}

// Labels can move every second. Only heights, colours and the hover outline paint the strip.
private struct MemoryStrip: View, Equatable {
    let bars: [RamBar]
    let ramColumn: Int?

    nonisolated static func == (a: Self, b: Self) -> Bool {
        guard a.ramColumn == b.ramColumn, a.bars.count == b.bars.count else { return false }
        for (left, right) in zip(a.bars, b.bars) {
            if left.left != right.left || left.width != right.width ||
                left.height != right.height || left.reading.tone != right.reading.tone { return false }
        }
        return true
    }

    var body: some View {
        Canvas { context, size in
            for (index, bar) in bars.enumerated() {
                let height = bar.height * size.height
                let box = CGRect(x: bar.left * size.width + 0.7, y: size.height - height,
                                 width: max(1, bar.width * size.width - 1.4), height: height)
                let color = bar.reading.tone == .good ? Palette.accent : bar.reading.tone.color
                if height > 0 {
                    context.fill(Path(roundedRect: box, cornerRadius: 1), with: .color(color))
                }
                if index == ramColumn {
                    let target = CGRect(x: box.minX, y: 0, width: box.width, height: size.height)
                    context.stroke(Path(target), with: .color(Palette.text), lineWidth: 1)
                }
            }
        }
    }
}

/// The plot stays mounted as runs leave the window. A short click still belongs to the run.
private struct TimelinePan: ViewModifier {
    let width: CGFloat
    let act: Act
    @GestureState private var dragging = false
    @State private var lastOffset: CGFloat?

    func body(content: Content) -> some View {
        content.highPriorityGesture(
            DragGesture(minimumDistance: 4)
                .updating($dragging) { _, active, _ in active = true }
                .onChanged(move)
                .onEnded { value in
                    move(value)
                    lastOffset = nil
                }
        )
        .onChange(of: dragging) { if !dragging { lastOffset = nil } }
    }

    private func move(_ value: DragGesture.Value) {
        let x = value.startLocation.x
        let delta = value.translation.width
        guard width > 0, x >= 0, x <= width, lastOffset != delta,
              lastOffset != nil || abs(delta) >= 4 else { return }
        let start = lastOffset == nil ? Double(x / width) : nil
        lastOffset = delta
        act(.dragTimeline(start: start, offset: Double(delta / width)))
    }
}
