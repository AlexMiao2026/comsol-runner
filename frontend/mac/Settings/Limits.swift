import Backend
import Shared
import SwiftUI

func markerColor(_ limit: Limit) -> Color {
    switch limit {
    case .memoryHold: Palette.ok
    case .memoryFreeze: Palette.ramFreeze
    case .memoryStop: Palette.bad
    default: Palette.dim
    }
}

struct LimitBar: View {
    let card: Card
    let gauge: LimitGauge
    let preview: (limit: Limit, value: UInt32)?
    let drag: (UInt32) -> Void
    let drop: (UInt32) -> Void
    @FocusState private var active: Bool

    private var cpu: Bool { gauge.limit == .cores }

    var body: some View {
        VStack(alignment: .leading, spacing: 5) {
            HStack(spacing: 6) {
                Text(gauge.name).frame(minWidth: 110, alignment: .leading)
                LimitInput(name: gauge.name, value: gauge.value, maximum: gauge.most, set: drop)
                Text(gauge.entrySuffix).font(.small).foregroundStyle(Palette.dim)
                Spacer()
                if cpu {
                    Text(gauge.usage).font(.small).foregroundStyle(Palette.dim)
                } else {
                    Text(card.booked).font(.small).foregroundStyle(Palette.accent)
                    Text(card.remaining).font(.small).foregroundStyle(Palette.dim)
                }
            }
            GeometryReader { box in
                let width = box.size.width
                let limit = width * CGFloat(gauge.value) / CGFloat(gauge.most)
                ZStack(alignment: .leading) {
                    if cpu {
                        cpuTrack
                    } else {
                        memoryTrack(width, limit)
                    }
                    Capsule().fill(Palette.text)
                        .overlay(Capsule().strokeBorder(Palette.panel, lineWidth: 2))
                        .frame(width: 14, height: 26).offset(x: limit - 7)
                    if !cpu {
                        ForEach(card.bands, id: \.limit) { band in
                            let pct = preview?.limit == band.limit ? preview?.value ?? band.value : band.value
                            Capsule().fill(markerColor(band.limit)).frame(width: 3, height: 26)
                                .offset(x: width * card.physicalFraction * CGFloat(pct) / 100 - 1.5)
                        }
                    }
                }
                .frame(width: width, height: 26, alignment: .leading)
                .contentShape(.rect)
                .gesture(
                    DragGesture(minimumDistance: 0)
                        .onChanged { drag(value(at: $0.location.x, of: width)) }
                        .onEnded { drop(value(at: $0.location.x, of: width)) }
                )
            }
            .frame(height: 26)
            .focusable()
            .focused($active)
            .onMoveCommand { direction in
                if direction == .left, gauge.value > 1 { drop(gauge.value - 1) }
                if direction == .right, gauge.value < gauge.most { drop(gauge.value + 1) }
            }
            .accessibilityElement()
            .accessibilityLabel(gauge.name)
            .accessibilityValue(gauge.text)
            .accessibilityAdjustableAction { direction in
                if direction == .decrement, gauge.value > 1 { drop(gauge.value - 1) }
                if direction == .increment, gauge.value < gauge.most { drop(gauge.value + 1) }
            }
            HStack(spacing: 12) {
                if cpu {
                    ForEach(card.coreBands.indices, id: \.self) { index in
                        let group = card.coreBands[index]
                        HStack(spacing: 6) {
                            RoundedRectangle(cornerRadius: 2).fill(index == 0 ? Palette.accent : Palette.coreSecondary)
                                .frame(width: 9, height: 9)
                            Text(group.label)
                        }
                    }
                } else {
                    RoundedRectangle(cornerRadius: 2).fill(Palette.accent).frame(width: 14, height: 9)
                    Text(card.physicalLabel)
                    Spacer()
                    Rectangle().strokeBorder(Palette.dim, style: StrokeStyle(lineWidth: 1, dash: [3, 2]))
                        .frame(width: 14, height: 9)
                    Text(card.virtualLabel).help("Extra booking capacity above physical RAM.")
                }
            }.font(.small).foregroundStyle(Palette.dim)
        }
    }

    private var cpuTrack: some View {
        Canvas { context, size in
            let step = size.width / CGFloat(gauge.most)
            let rows = CGFloat(card.coreBands.map(\.rows).max() ?? 1)
            let height = (size.height + 2) / rows - 2
            var column = 0
            for (index, group) in card.coreBands.enumerated() {
                let color = index == 0 ? Palette.accent : Palette.coreSecondary
                for _ in 0..<group.cores {
                    let ink = column < Int(gauge.value) ? color : color.on(Palette.panel, 0.26)
                    for row in 0..<group.rows {
                        let cell = CGRect(x: CGFloat(column) * step + min(1, step * 0.15),
                                          y: size.height - height - CGFloat(row) * (height + 2),
                                          width: step - min(2, step * 0.3), height: height)
                        context.fill(Path(roundedRect: cell, cornerRadius: 2), with: .color(ink))
                    }
                    column += 1
                }
            }
        }.frame(height: 20)
    }

    private func memoryTrack(_ width: CGFloat, _ limit: CGFloat) -> some View {
        let physical = card.physicalFraction * width
        return ZStack(alignment: .leading) {
            Palette.hover.frame(width: physical)
            Palette.accent.on(Palette.panel, 0.45).frame(width: limit)
            Palette.accent.frame(width: width * card.bookedFraction)
            Rectangle().strokeBorder(Palette.dim, style: StrokeStyle(lineWidth: 1.5, dash: [5, 4]))
                .frame(width: width - physical).offset(x: physical)
        }
        .frame(width: width, height: 20, alignment: .leading)
        .clipShape(.rect(cornerRadius: 4))
    }

    private func value(at x: CGFloat, of width: CGFloat) -> UInt32 {
        UInt32(min(CGFloat(gauge.most), max(1, (x / max(width, 1) * CGFloat(gauge.most)).rounded())))
    }
}

struct LimitInput: View {
    let name: String
    let value: UInt32
    var minimum: UInt32 = 1
    let maximum: UInt32
    var ink: Color = Palette.text
    var preview: ((UInt32?) -> Void)? = nil
    let set: (UInt32) -> Void
    @State private var typed = ""
    @FocusState private var active: Bool

    var body: some View {
        TextField(name, text: $typed)
            .textFieldStyle(.plain)
            .focused($active)
            .accessibilityLabel(name)
            .foregroundStyle(ink)
            .padding(.horizontal, 6)
            .frame(width: maximum <= 100 ? 48 : 78, height: 26)
            .background(Palette.page, in: .rect(cornerRadius: 6))
            .overlay(RoundedRectangle(cornerRadius: 6).strokeBorder(active ? Palette.accent : Palette.edge))
            .onAppear { typed = "\(value)" }
            .onChange(of: value) { if !active { typed = "\(value)" } }
            .onChange(of: typed) {
                if active { preview?(UInt32(typed).flatMap { (minimum...maximum).contains($0) ? $0 : nil }) }
            }
            .onSubmit { active = false }
            .onExitCommand { typed = "\(value)"; active = false }
            .onChange(of: active) {
                if !active {
                    preview?(nil)
                    if let next = UInt32(typed), next >= minimum, next <= maximum, next != value { set(next) }
                    typed = "\(value)"
                }
            }
    }
}

struct KeepField: View {
    let gb: UInt32
    let set: (UInt32) -> Void

    var body: some View {
        HStack(spacing: 5) {
            Text("keep")
            LimitInput(name: "GB of disk to keep free", value: gb, minimum: 0, maximum: .max, set: set)
            Text("GB free")
        }
        .foregroundStyle(Palette.dim)
    }
}
