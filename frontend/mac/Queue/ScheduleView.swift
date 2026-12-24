import Backend
import Shared
import SwiftUI

/// All computers use the same axis and scroll vertically as a unit.
struct ScheduleView: View {
    let schedule: Schedule
    let options: TimelineOptions
    @Binding var hovered: String?
    let size: CGSize
    let inspect: (String) -> Void
    let act: Act
    @State private var ramColumn: Int?
    @State private var lanesHeight: CGFloat?
    @State private var lanesPosition = ScrollPosition(edge: .top)
    @State private var lanesOffset: CGFloat = 0
    @State private var axisHovered = false

    private var compact: Bool { size.width <= 1180 }
    private var labelWidth: CGFloat { compact ? 104 : 116 }
    private let slotsWidth: CGFloat = 26
    private let progressWidth: CGFloat = 54
    private let nextGap: CGFloat = 24
    private var plotWidth: CGFloat { max(0, size.width - 40 - labelWidth - slotsWidth) }
    private var historyWidth: CGFloat { options.showNext ? plotWidth * 2 / 3 : max(0, plotWidth - progressWidth) }
    private var nextLeft: CGFloat { historyWidth + progressWidth + nextGap }
    private var nextWidth: CGFloat { max(0, plotWidth - nextLeft) }
    private let zoomHelp = "Scroll or pinch anywhere on the timeline to zoom. Hold Shift to scroll instead."

    private func fraction(_ x: CGFloat) -> Double {
        Double(min(1, max(0, x / max(1, historyWidth))))
    }

    private var core: CGFloat {
        let rows = schedule.lanes.reduce(CGFloat.zero) { $0 + CGFloat($1.rows) }
        return min(10, size.height * 0.21 / max(1, rows))
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            navigation.padding(.bottom, 4)
            chart
        }
    }

    private var chart: some View {
        let base = core
        let limit = size.height * 0.32
        return VStack(alignment: .leading, spacing: 0) {
            axis
            ScrollView {
                VStack(spacing: 7) {
                    ForEach(schedule.lanes, id: \.id) { lane in
                        let step = max(base, CGFloat(lane.minCore), 28 / CGFloat(lane.rows))
                        VStack(spacing: 4) {
                            HStack(alignment: .top, spacing: 0) {
                                title(lane).frame(width: labelWidth, alignment: .leading)
                                slots(lane, step: step).frame(width: slotsWidth)
                                track(lane, step: step)
                            }
                            if options.showRam { ram(lane) }
                        }
                    }
                }
                .onGeometryChange(for: CGFloat.self, of: \.size.height) { lanesHeight = $0 }
            }
            .scrollBounceBehavior(.basedOnSize)
            .scrollPosition($lanesPosition)
            .onScrollGeometryChange(for: CGFloat.self, of: { $0.contentOffset.y }) { _, y in lanesOffset = y }
            .frame(height: schedule.lanes.isEmpty ? 0 : min(limit, lanesHeight ?? limit))
            .overlay {
                Canvas { context, size in
                    let x = labelWidth + slotsWidth + historyWidth
                    var line = Path()
                    line.move(to: CGPoint(x: x, y: 0))
                    line.addLine(to: CGPoint(x: x, y: size.height))
                    context.stroke(line, with: .color(schedule.showNow ? Palette.text : Palette.dim),
                                   style: .init(lineWidth: 2, dash: schedule.showNow ? [] : [5, 3]))
                }
                .allowsHitTesting(false)
            }
            if !schedule.detail.isEmpty {
                Text(schedule.detail).lineLimit(1).truncationMode(.middle)
                    .help(schedule.detail).textSelection(.enabled).padding(.vertical, 6)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .background {
            TimeRulerInput(zoom: { x, inward in
                if inward ? schedule.canZoomIn : schedule.canZoomOut {
                    act(.zoom(at: fraction(x - labelWidth - slotsWidth), inward: inward))
                }
            }, scrollLanes: { delta in
                guard let lanesHeight, lanesHeight > limit else { return false }
                lanesPosition.scrollTo(y: min(lanesHeight - limit, max(0, lanesOffset - delta)))
                return true
            })
            .allowsHitTesting(false)
        }
    }

    private var navigation: some View {
        HStack(spacing: compact ? 8 : 12) {
            Text("Run timeline").font(.system(size: 15, weight: .semibold)).accessibilityAddTraits(.isHeader)
            if !compact {
                Text(schedule.range).font(.small).foregroundStyle(Palette.dim).lineLimit(1).help(schedule.range)
            }
            Spacer(minLength: 0)
            Button("Compress idle") { act(.compressIdle(enabled: !schedule.compressIdle)) }
                .buttonStyle(PlainButton(picked: schedule.compressIdle))
                .foregroundStyle(schedule.compressIdle ? Palette.text : Palette.dim)
                .accessibilityAddTraits(schedule.compressIdle ? .isSelected : [])
                .help("Shorten idle time to thin bands where no computer was running a job.")
            HStack(spacing: 2) {
                Button("Zoom out", systemImage: "minus") { act(.zoom(at: schedule.zoomAt, inward: false)) }
                    .help("Zoom out").disabled(!schedule.canZoomOut)
                Button("Zoom in", systemImage: "plus") { act(.zoom(at: schedule.zoomAt, inward: true)) }
                    .help("Zoom in").disabled(!schedule.canZoomIn)
            }
            .labelStyle(.iconOnly)
            .buttonStyle(PlainButton())
            HStack(spacing: 2) {
                Button("Earlier", systemImage: "arrow.left") { act(.pan(forward: false)) }
                    .labelStyle(.iconOnly).help("Earlier").disabled(!schedule.earlier)
                Button("Later", systemImage: "arrow.right") { act(.pan(forward: true)) }
                    .labelStyle(.iconOnly).help("Later").disabled(!schedule.later)
                Button("Live") { act(.live) }.help("Follow the latest run")
                    .buttonStyle(PlainButton(picked: schedule.live))
                    .accessibilityAddTraits(schedule.live ? .isSelected : [])
            }
            .buttonStyle(PlainButton())
        }
    }

    private var axis: some View {
        HStack(spacing: 0) {
            Group {
                if compact {
                    Text(schedule.shortRange).font(.small).foregroundStyle(Palette.dim)
                        .lineLimit(1).help(schedule.range)
                } else { Color.clear }
            }
            .frame(width: labelWidth + slotsWidth, alignment: .leading)
            ruler
            if options.showNext {
                Text("Next up").font(.small.weight(.semibold)).accessibilityAddTraits(.isHeader)
                    .padding(.leading, progressWidth + nextGap)
            }
        }
        .frame(height: 26)
    }

    private var ruler: some View {
        ZStack(alignment: .topLeading) {
            (axisHovered ? Palette.panel : Color.clear)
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
        .frame(width: historyWidth, height: 26)
        .contentShape(.rect)
        .onTapGesture { point in act(.focus(at: fraction(point.x))) }
        .onHover { axisHovered = $0 }
        .focusable()
        .onKeyPress(keys: [.space, .return]) { _ in act(.focus(at: 0.5)); return .handled }
        .accessibilityElement()
        .accessibilityLabel("Zoom in on the time axis")
        .accessibilityAddTraits(.isButton)
        .accessibilityAction { act(.focus(at: 0.5)) }
        .help("Click to focus on a time. \(zoomHelp)")
    }

    private func ram(_ lane: Lane) -> some View {
        let sample = ramColumn.flatMap { lane.bars.indices.contains($0) ? lane.bars[$0].reading : nil } ?? lane.ram
        return HStack(spacing: 0) {
            Text("\(sample.label) \(sample.usage)")
                .lineLimit(1).frame(width: labelWidth + slotsWidth, alignment: .leading)
            Canvas { context, size in
                for (index, bar) in lane.bars.enumerated() {
                    let height = bar.height * size.height
                    let box = CGRect(x: bar.left * size.width + 0.7, y: size.height - height,
                                     width: max(1, bar.width * size.width - 1.4), height: height)
                    let color = bar.reading.tone == .good ? Palette.accent : bar.reading.tone.color
                    context.fill(Path(roundedRect: box, cornerRadius: 1), with: .color(color))
                    if index == ramColumn {
                        let target = CGRect(x: box.minX, y: 0, width: box.width, height: size.height)
                        context.stroke(Path(target), with: .color(Palette.text), lineWidth: 1)
                    }
                }
            }
            .frame(width: historyWidth, height: 16)
            .contentShape(.rect)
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
        .font(.system(size: 11).monospacedDigit())
        .frame(height: 16)
        .help(sample.about)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(sample.about)
    }

    private func title(_ lane: Lane) -> some View {
        VStack(alignment: .leading, spacing: 3) {
            HStack(spacing: 8) {
                Image(systemName: lane.system.symbol).foregroundStyle(Palette.dim)
                Text(lane.name).font(.system(size: 14, weight: .semibold)).lineLimit(1).help(lane.name)
            }
            Text(lane.usage).font(.small).foregroundStyle(Palette.dim)
            if !lane.closed.isEmpty { Text(lane.closed).font(.small).foregroundStyle(lane.closedTone.color) }
            if let helper = lane.helper {
                HelperButton(helper) { act(.helper(machine: lane.id, connect: $0)) }
            }
        }
        .padding(.top, 2)
    }

    private func slots(_ lane: Lane, step: CGFloat) -> some View {
        let height = CGFloat(lane.rows) * step
        return ZStack(alignment: .topTrailing) {
            Color.clear
            ForEach(lane.slots, id: \.row) { slot in
                let last = slot.row + 1 == lane.rows
                let top = CGFloat(slot.row) * step
                // Keep the last number legible when the final group contains fewer than four slots.
                if last || top + 24 <= height || slot.row == 0 {
                    Text(slot.text).font(.system(size: 11).monospacedDigit()).foregroundStyle(Palette.dim)
                        .fixedSize().frame(height: 12).padding(.trailing, 6)
                        .offset(y: last && slot.row > 0 ? max(12, height - 12) : top)
                }
            }
        }
        .frame(height: height)
        .accessibilityHidden(true)
    }

    private func track(_ lane: Lane, step: CGFloat) -> some View {
        let height = CGFloat(lane.rows) * step
        return ZStack(alignment: .topLeading) {
            grid(lane, step: step).help(zoomHelp)
            if lane.progress.isEmpty {
                Text("—").font(.small).foregroundStyle(Palette.dim)
                    .frame(width: progressWidth, height: height).offset(x: historyWidth)
            }
            if options.showNext, lane.nextUp.isEmpty {
                Text("No jobs to show").font(.small).foregroundStyle(Palette.dim)
                    .frame(width: nextWidth, height: height).offset(x: nextLeft)
            }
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
            ForEach(lane.clips, id: \.key) { clip in
                // Keep a point event visible even at the very end of a broad time range.
                let width = max(3, CGFloat(clip.width) * historyWidth)
                let left = min(CGFloat(clip.left) * historyWidth, max(0, historyWidth - width))
                button(clip, .history, x: left, width: width, step: step)
            }
            ForEach(lane.progress, id: \.key) { clip in
                button(clip, .progress, x: historyWidth, width: progressWidth, step: step)
            }
            ForEach(options.showNext ? lane.nextUp : [], id: \.key) { clip in
                button(clip, .next, x: nextLeft, width: nextWidth, step: step)
            }
        }
        .frame(width: plotWidth, height: height, alignment: .topLeading)
        .clipped()
        .accessibilityElement(children: .contain)
        .accessibilityLabel("Runs on \(lane.name)")
    }

    private func grid(_ lane: Lane, step: CGFloat) -> some View {
        Canvas { context, size in
            let columns = [(CGFloat.zero, historyWidth), (historyWidth, progressWidth), (nextLeft, nextWidth)]
            for (x, width) in columns {
                let column = CGRect(x: x, y: 0, width: width, height: size.height)
                context.fill(Path(column), with: .color(x == 0 ? Palette.panel : Palette.raised))
                for row in stride(from: 4, through: Int(lane.rows), by: 4) {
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

    private func button(_ clip: Clip, _ kind: ClipButton.Kind, x: CGFloat, width: CGFloat, step: CGFloat) -> some View {
        ClipButton(clip: clip, kind: kind, showNow: schedule.showNow,
                   width: width, height: CGFloat(clip.rows) * step - 1, hovered: $hovered, inspect: inspect, act: act)
            .offset(x: x, y: CGFloat(clip.top) * step)
            .zIndex(clip.picked || hovered == clip.entry ? 1 : 0)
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
