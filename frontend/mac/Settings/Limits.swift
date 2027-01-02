import Backend
import Shared
import SwiftUI

struct LimitBar: View {
    let gauge: LimitGauge
    let drag: (UInt32) -> Void
    let drop: (UInt32) -> Void
    @FocusState private var active: Bool

    var body: some View {
        VStack(spacing: 5) {
            HStack(spacing: 6) {
                Text(gauge.name).frame(minWidth: 92, alignment: .leading)
                if let suffix = gauge.entrySuffix {
                    LimitInput(name: gauge.name, value: gauge.value, maximum: gauge.inputMax, set: drop)
                    Text(suffix).font(.small).foregroundStyle(Palette.dim)
                } else {
                    Text(gauge.text).font(.small).foregroundStyle(Palette.dim)
                }
                Spacer()
                if !gauge.oursText.isEmpty {
                    Group {
                        Text("In use:")
                        key(Palette.accent, gauge.oursText)
                        key(Palette.hue(5), gauge.othersText)
                    }
                    .font(.small)
                    .foregroundStyle(Palette.dim)
                }
            }
            GeometryReader { box in
                let width = box.size.width
                let limit = width * CGFloat(gauge.sliderValue) / CGFloat(gauge.most)
                ZStack(alignment: .leading) {
                    Palette.raised
                    Palette.accent.on(Palette.panel, 0.25).frame(width: limit)
                    Palette.accent.frame(width: width * gauge.ours)
                    Palette.hue(5).frame(width: width * gauge.others).frame(maxWidth: .infinity, alignment: .trailing)
                    Canvas { context, size in
                        let step = gauge.most > 40 ? 4 : 1
                        for n in stride(from: step, to: Int(gauge.most), by: step) {
                            let x = size.width * CGFloat(n) / CGFloat(gauge.most)
                            context.fill(Path(CGRect(x: x - 2, y: 0, width: 2, height: size.height)), with: .color(Palette.panel))
                        }
                    }
                }
                .frame(height: 12)
                .clipShape(.rect(cornerRadius: 5))
                .overlay(alignment: .leading) { Capsule().fill(.white).frame(width: 4, height: 20).offset(x: limit - 2) }
                .contentShape(.rect)
                .gesture(
                    DragGesture(minimumDistance: 0)
                        .onChanged { drag(value(at: $0.location.x, of: width)) }
                        .onEnded { drop(value(at: $0.location.x, of: width)) }
                )
            }
            .frame(height: 20)
            .focusable()
            .focused($active)
            .onMoveCommand { direction in
                if direction == .left, gauge.sliderValue > gauge.sliderMin { drop(gauge.sliderValue - 1) }
                if direction == .right, gauge.sliderValue < gauge.most { drop(gauge.sliderValue + 1) }
            }
            .accessibilityElement()
            .accessibilityLabel(gauge.name)
            .accessibilityValue(gauge.text)
            .accessibilityAdjustableAction { direction in
                if direction == .decrement, gauge.sliderValue > gauge.sliderMin { drop(gauge.sliderValue - 1) }
                if direction == .increment, gauge.sliderValue < gauge.most { drop(gauge.sliderValue + 1) }
            }
        }
    }

    private func value(at x: CGFloat, of width: CGFloat) -> UInt32 {
        UInt32(min(CGFloat(gauge.most), max(CGFloat(gauge.sliderMin), (x / width * CGFloat(gauge.most)).rounded())))
    }

    private func key(_ color: Color, _ text: String) -> some View {
        HStack(spacing: 5) {
            RoundedRectangle(cornerRadius: 3).fill(color).frame(width: 11, height: 11)
            Text(text)
        }
    }
}

struct LimitInput: View {
    let name: String
    let value: UInt32
    var minimum: UInt32 = 1
    let maximum: UInt32
    let set: (UInt32) -> Void
    @State private var typed = ""
    @FocusState private var active: Bool

    var body: some View {
        TextField(name, text: $typed)
            .textFieldStyle(.plain)
            .focused($active)
            .accessibilityLabel(name)
            .foregroundStyle(Palette.text)
            .padding(.horizontal, 6)
            .frame(width: maximum <= 100 ? 48 : 78, height: 26)
            .background(Palette.page, in: .rect(cornerRadius: 6))
            .overlay(RoundedRectangle(cornerRadius: 6).strokeBorder(active ? Palette.accent : Palette.edge))
            .onAppear { typed = "\(value)" }
            .onChange(of: value) { if !active { typed = "\(value)" } }
            .onSubmit { active = false }
            .onExitCommand { typed = "\(value)"; active = false }
            .onChange(of: active) {
                if !active {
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
