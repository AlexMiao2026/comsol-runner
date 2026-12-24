import Backend
import Shared
import SwiftUI

struct SolverPlot: View {
    let chart: SolverChart
    @State private var counts = false
    @State private var cursor: Int?

    private var last: Int { chart.points.count - 1 }
    private var selected: Int { min(last, cursor ?? (last * 2 / 3)) }
    private var label: String {
        let point = chart.points[selected]
        return counts ? point.countLabel : point.timeLabel
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack(spacing: 6) {
                Image(systemName: "chart.xyaxis.line").foregroundStyle(Palette.ok)
                Text("Solver").font(.strong)
                Spacer(minLength: 4)
                Picker("Solver chart", selection: $counts) {
                    Text("Batch time").tag(false)
                    Text("Samples").tag(true)
                }
                .labelsHidden().pickerStyle(.segmented).fixedSize()
            }
            HStack(spacing: 6) {
                VStack(alignment: .trailing, spacing: 0) {
                    ForEach(counts ? chart.counts : chart.times, id: \.self) { tick in
                        Text(tick)
                        if tick != (counts ? chart.counts : chart.times).last { Spacer() }
                    }
                }
                .fixedSize(horizontal: true, vertical: false)
                .padding(.vertical, -6)
                GeometryReader { box in
                    Canvas { context, size in draw(&context, size: size) }
                        .overlay(alignment: .topLeading) {
                            ForEach(chart.points.indices.filter { !chart.points[$0].tick.isEmpty }, id: \.self) { index in
                                let x = box.size.width * CGFloat(index) / CGFloat(last)
                                Text(chart.points[index].tick)
                                    .position(x: x, y: box.size.height + 12)
                            }
                            let x = box.size.width * CGFloat(selected) / CGFloat(last)
                            Text(label).fontWeight(.semibold).foregroundStyle(Palette.text)
                                .padding(.horizontal, 6).padding(.vertical, 4)
                                .background(Palette.raised, in: .rect(cornerRadius: 5))
                                .position(x: min(max(72, x), box.size.width - 72), y: 6)
                        }
                        .contentShape(.rect)
                        .onContinuousHover { phase in
                            if case .active(let point) = phase {
                                let x = min(1, max(0, point.x / max(1, box.size.width)))
                                cursor = Int((x * CGFloat(last)).rounded())
                            }
                        }
                }
            }
            .font(.system(size: 11).monospacedDigit())
            .foregroundStyle(Palette.dim)
            .frame(height: 106)
            .padding(.bottom, 18)
            .focusable()
            .onKeyPress(keys: [.leftArrow, .rightArrow]) { key in
                cursor = min(last, max(0, selected + (key.key == .leftArrow ? -1 : 1)))
                return .handled
            }
            .accessibilityElement(children: .ignore)
            .accessibilityLabel(label)
            .accessibilityAdjustableAction { direction in
                cursor = min(last, max(0, selected + (direction == .increment ? 1 : -1)))
            }
        }
        .frame(maxWidth: .infinity)
    }

    private func draw(_ context: inout GraphicsContext, size: CGSize) {
        for index in 0...4 {
            let y = CGFloat(index) * size.height / 4
            var rule = Path()
            rule.move(to: CGPoint(x: 0, y: y))
            rule.addLine(to: CGPoint(x: size.width, y: y))
            context.stroke(rule, with: .color(Palette.line), style: StrokeStyle(lineWidth: 1, dash: [3, 4]))
        }
        var path = Path()
        var marker = CGPoint.zero
        for (index, point) in chart.points.enumerated() {
            let x = size.width * CGFloat(index) / CGFloat(last)
            let y = size.height * (1 - (counts ? point.count : point.time))
            let position = CGPoint(x: x, y: y)
            if index == 0 { path.move(to: position) } else { path.addLine(to: position) }
            if index == selected { marker = position }
        }
        context.stroke(path, with: .color(Palette.ok), lineWidth: 1.5)
        path.addLine(to: CGPoint(x: size.width, y: size.height))
        path.addLine(to: CGPoint(x: 0, y: size.height))
        context.fill(path, with: .color(Palette.ok.opacity(0.06)))
        context.fill(Path(CGRect(x: marker.x, y: 0, width: 1, height: size.height)), with: .color(Palette.edge))
        let dot = CGRect(x: marker.x - 3.5, y: marker.y - 3.5, width: 7, height: 7)
        context.fill(Path(ellipseIn: dot), with: .color(Palette.ok))
    }
}
