import Backend
import Shared
import SwiftUI

/// A bar with a handle: the handle is the limit for COMSOL, the fill is what is in use.
struct LimitBar: View {
    let gauge: LimitGauge
    let drag: (UInt32) -> Void
    let drop: (UInt32) -> Void
    @FocusState private var active: Bool

    var body: some View {
        VStack(spacing: 5) {
            HStack(spacing: 6) {
                Text(gauge.name).frame(width: 62, alignment: .leading)
                Text(gauge.text).font(.system(size: 15, weight: .semibold))
                Spacer()
                Group {
                    Text("In use:")
                    key(Palette.accent, gauge.oursText)
                    key(Palette.hue(5), gauge.othersText)
                }
                .font(.small)
                .foregroundStyle(Palette.dim)
            }
            GeometryReader { box in
                let width = box.size.width
                let limit = width * CGFloat(gauge.value) / CGFloat(gauge.most)
                ZStack(alignment: .leading) {
                    Palette.raised
                    Palette.accent.on(Palette.panel, 0.25).frame(width: limit)
                    Palette.accent.frame(width: width * gauge.ours)
                    Palette.hue(5).frame(width: width * gauge.others).frame(maxWidth: .infinity, alignment: .trailing)
                    Canvas { context, size in
                        // One part for each core or GB, for every fourth where that would be too fine.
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
                if direction == .left, gauge.value > 1 { drop(gauge.value - 1) }
                if direction == .right, gauge.value < gauge.most { drop(gauge.value + 1) }
            }
            .accessibilityElement()
            .accessibilityLabel("Most \(gauge.name.lowercased()) for COMSOL")
            .accessibilityValue(gauge.text)
            .accessibilityAdjustableAction { direction in
                if direction == .decrement, gauge.value > 1 { drop(gauge.value - 1) }
                if direction == .increment, gauge.value < gauge.most { drop(gauge.value + 1) }
            }
        }
    }

    private func value(at x: CGFloat, of width: CGFloat) -> UInt32 {
        UInt32(min(CGFloat(gauge.most), max(1, (x / width * CGFloat(gauge.most)).rounded())))
    }

    private func key(_ color: Color, _ text: String) -> some View {
        HStack(spacing: 5) {
            RoundedRectangle(cornerRadius: 3).fill(color).frame(width: 11, height: 11)
            Text(text)
        }
    }
}

/// GB of disk that stay free. It counts when the field is left or with Enter.
struct KeepField: View {
    let gb: UInt32
    let set: (UInt32) -> Void
    @State private var typed = ""
    @FocusState private var active: Bool

    var body: some View {
        HStack(spacing: 5) {
            Text("keep")
            TextField("GB of disk to keep free", text: $typed)
                .textFieldStyle(.plain)
                .focused($active)
                .foregroundStyle(Palette.text)
                .padding(.horizontal, 6)
                .frame(width: 54, height: 26)
                .background(Palette.page, in: .rect(cornerRadius: 6))
                .overlay(RoundedRectangle(cornerRadius: 6).strokeBorder(active ? Palette.accent : Palette.edge))
                .onAppear { typed = "\(gb)" }
                .onChange(of: gb) { if !active { typed = "\(gb)" } }
                .onSubmit { active = false }
                .onChange(of: active) { if !active { done() } }
            Text("GB free")
        }
        .foregroundStyle(Palette.dim)
    }

    private func done() {
        if let wanted = UInt32(typed), wanted != gb { set(wanted) }
        typed = "\(gb)"
    }
}
