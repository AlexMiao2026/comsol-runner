import Backend
import Shared
import SwiftUI

/// All computers use the same axis and scroll vertically as a unit.
struct ScheduleView: View {
    let schedule: Schedule
    let spans: [Backend.Span]
    @Binding var hovered: String?
    let available: CGFloat
    let act: Act
    @State private var width: CGFloat = 0
    @State private var axisHovered = false

    private let labelWidth: CGFloat = 116
    private let slotsWidth: CGFloat = 26
    private let gap: CGFloat = 8

    private var core: CGFloat {
        let room = available - CGFloat(max(0, schedule.lanes.count - 1)) * gap
        let rows = schedule.lanes.reduce(CGFloat.zero) { $0 + CGFloat($1.rows) }
        return min(10, max(4, room / max(1, rows)))
    }

    var body: some View {
        let step = core
        let height = schedule.lanes.reduce(CGFloat.zero) { $0 + max(44, CGFloat($1.rows) * step) + gap }
        VStack(alignment: .leading, spacing: 0) {
            navigation.padding(.bottom, 4)
            axis
            ScrollView {
                VStack(spacing: gap) {
                    ForEach(schedule.lanes, id: \.id) { lane in
                        HStack(alignment: .top, spacing: 0) {
                            title(lane).frame(width: labelWidth, alignment: .leading)
                            slots(lane, step: step).frame(width: slotsWidth)
                            track(lane, step: step)
                        }
                        .frame(minHeight: 44, alignment: .top)
                    }
                }
            }
            .scrollBounceBehavior(.basedOnSize)
            .frame(height: min(available, max(0, height - gap)))
            if !schedule.detail.isEmpty {
                Text(schedule.detail).lineLimit(1).truncationMode(.middle)
                    .help(schedule.detail).textSelection(.enabled).padding(.vertical, 6)
            }
        }
    }

    private var navigation: some View {
        HStack(spacing: 12) {
            Text("Run timeline").font(.system(size: 15, weight: .semibold)).accessibilityAddTraits(.isHeader)
            Text(schedule.range).foregroundStyle(Palette.dim).lineLimit(1).help(schedule.range)
            Spacer(minLength: 0)
            HStack(spacing: 2) {
                Button("Zoom out", systemImage: "minus") { act(.zoom(at: schedule.zoomAt, inward: false)) }
                    .help("Zoom out").disabled(!schedule.canZoomOut)
                Button("Zoom in", systemImage: "plus") { act(.zoom(at: schedule.zoomAt, inward: true)) }
                    .help("Zoom in").disabled(!schedule.canZoomIn)
            }
            .labelStyle(.iconOnly)
            .buttonStyle(PlainButton())
            HStack(spacing: 2) {
                ForEach(spans, id: \.minutes) { span in
                    Button(span.choice.name) { act(.span(minutes: span.minutes)) }
                        .buttonStyle(PlainButton(picked: span.choice.picked))
                        .accessibilityAddTraits(span.choice.picked ? .isSelected : [])
                }
            }
            HStack(spacing: 2) {
                Button("Earlier", systemImage: "arrow.left") { act(.pan(forward: false)) }
                    .labelStyle(.iconOnly).help("Earlier").disabled(!schedule.earlier)
                Button("Later", systemImage: "arrow.right") { act(.pan(forward: true)) }
                    .labelStyle(.iconOnly).help("Later").disabled(!schedule.later)
                Button("Live") { act(.live) }.help("Follow the latest run")
            }
            .buttonStyle(PlainButton())
        }
    }

    private var axis: some View {
        ZStack(alignment: .topLeading) {
            (axisHovered ? Palette.panel : Color.clear)
                .onGeometryChange(for: CGFloat.self, of: \.size.width) { pixels in
                    width = pixels
                    act(.width(pixels: Double(pixels)))
                }
            ForEach(schedule.marks.filter { !$0.text.isEmpty }, id: \.at) { mark in
                Text(mark.text).font(.small.monospacedDigit()).foregroundStyle(Palette.dim).fixedSize()
                    .position(x: mark.at * width, y: 12)
            }
            if schedule.showNow {
                Text(schedule.clock).font(.small.weight(.semibold).monospacedDigit())
                    .foregroundStyle(Palette.page).fixedSize()
                    .padding(.horizontal, 5)
                    .background(Palette.text, in: .rect(cornerRadius: 4))
                    .position(x: schedule.now * width, y: 12)
            }
        }
        .frame(height: 24)
        .contentShape(.rect)
        .overlay { TimeRulerInput(act: act) }
        .onHover { axisHovered = $0 }
        .focusable()
        .onKeyPress(keys: [.space, .return]) { _ in act(.focus(at: 0.5)); return .handled }
        .accessibilityElement()
        .accessibilityLabel("Zoom in on the time axis")
        .accessibilityAddTraits(.isButton)
        .accessibilityAction { act(.focus(at: 0.5)) }
        .help("Click to focus on a time. Scroll or pinch to zoom in or out.")
        .padding(.leading, labelWidth + slotsWidth)
    }

    private func title(_ lane: Lane) -> some View {
        VStack(alignment: .leading, spacing: 3) {
            HStack(spacing: 8) {
                Image(systemName: lane.system.symbol).foregroundStyle(Palette.dim)
                Text(lane.name).font(.system(size: 14, weight: .semibold)).lineLimit(1).help(lane.name)
            }
            Text(lane.usage).font(.small).foregroundStyle(Palette.dim)
            if !lane.closed.isEmpty { Text(lane.closed).font(.small).foregroundStyle(Palette.warn) }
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
        ZStack(alignment: .topLeading) {
            Canvas { context, size in
                for row in stride(from: 4, through: Int(lane.rows), by: 4) {
                    let line = CGRect(x: 0, y: CGFloat(row) * step - 1, width: size.width, height: 1)
                    context.fill(Path(line), with: .color(Color(hex: 0x283445)))
                }
                for mark in schedule.marks {
                    let line = CGRect(x: mark.at * size.width, y: 0, width: 1, height: size.height)
                    context.fill(Path(line), with: .color(Color(hex: 0x263143)))
                }
                if schedule.showNow {
                    let line = CGRect(x: schedule.now * size.width, y: 0, width: 1, height: size.height)
                    context.fill(Path(line), with: .color(Palette.text))
                }
            }
            ForEach(lane.clips, id: \.key) { clip in
                // Keep a point event visible even at the very end of a broad time range.
                let size = max(3, CGFloat(clip.width) * width - 1)
                ClipButton(clip: clip, width: size, height: CGFloat(clip.rows) * step - 1,
                           hovered: $hovered, act: act)
                    .offset(x: min(CGFloat(clip.left) * width, max(0, width - size)), y: CGFloat(clip.top) * step)
                    .zIndex(clip.picked || hovered == clip.entry ? 1 : 0)
            }
        }
        .frame(maxWidth: .infinity)
        .frame(height: CGFloat(lane.rows) * step)
        .background(Palette.panel)
        .clipped()
    }
}
