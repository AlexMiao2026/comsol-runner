import Backend
import Shared
import SwiftUI

/// The page Settings: a card for each computer.
public struct SettingsPage: View {
    let view: SettingsView
    let act: (SettingsIntent) -> Void
    @State private var width: CGFloat = 0

    public init(view: SettingsView, act: @escaping (SettingsIntent) -> Void) {
        self.view = view
        self.act = act
    }

    public var body: some View {
        ScrollView {
            // As many side by side as there is room for.
            let places = max(1, min(view.cards.count + 1, Int((width + gap) / (370 + gap))))
            LazyVGrid(columns: Array(repeating: GridItem(.flexible(), spacing: gap, alignment: .top), count: places), spacing: gap) {
                ForEach(view.cards, id: \.id) { Computer(card: $0, act: act) }
                AddComputer(form: view.add, act: act)
            }
            .frame(maxWidth: 1500, alignment: .leading)
            .onGeometryChange(for: CGFloat.self, of: \.size.width) { width = $0 }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(20)
        }
    }

    private let gap: CGFloat = 16
}

private struct Computer: View {
    let card: Card
    let act: (SettingsIntent) -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            HStack(spacing: 12) {
                Image(systemName: card.system.symbol).font(.system(size: 24, weight: .light)).foregroundStyle(Palette.accent).frame(width: 34)
                VStack(alignment: .leading, spacing: 2) {
                    Text(card.name).font(.system(size: 18, weight: .semibold))
                    Text(card.about).foregroundStyle(Palette.dim)
                }
            }
            HStack(spacing: 8) {
                Circle().frame(width: 9, height: 9)
                Text(card.status.text)
                Spacer()
                Button(card.busy.isEmpty ? "Check" : card.busy) { act(.check(machine: card.id)) }
                    .buttonStyle(PlainButton()).foregroundStyle(Palette.text)
                    .disabled(!card.busy.isEmpty)
            }
            .foregroundStyle(card.status.tone.color)
            part("Connection") {
                ForEach(card.connection, id: \.name) { fact in
                    VStack(alignment: .leading, spacing: 1) {
                        Text(fact.name).foregroundStyle(Palette.dim)
                        if let field = fact.field {
                            ConnectionField(label: fact.name, value: fact.value) {
                                act(.edit(machine: card.id, field: field, value: $0))
                            }
                            .disabled(!card.busy.isEmpty)
                        } else {
                            Text(fact.value).textSelection(.enabled)
                        }
                    }
                }
            }
            part("COMSOL may use at most", hint: "drag the white line") {
                ForEach(card.gauges, id: \.limit) { gauge in
                    LimitBar(gauge: gauge) { act(.drag(machine: card.id, limit: gauge.limit, value: $0)) } drop: {
                        act(.limit(machine: card.id, limit: gauge.limit, value: $0))
                    }
                }
                setting("GPU", card.gpu.text) {
                    if card.gpu.usable {
                        toggle("COMSOL may use the GPU", on: card.gpu.allowed) { act(.gpu(machine: card.id, allowed: $0)) }
                    }
                }
                setting("Disk", card.disk.text) {
                    KeepField(gb: card.disk.keep) { act(.keep(machine: card.id, gb: $0)) }
                }
                GeometryReader { box in
                    Color(hex: 0x24486d)
                    Palette.hues.last.frame(width: box.size.width * card.disk.used)
                }
                .frame(height: 6)
                .clipShape(.rect(cornerRadius: 3))
                .accessibilityHidden(true)
            }
            Palette.line.frame(height: 1)
            HStack(spacing: 10) {
                toggle("Takes new jobs", on: card.takesJobs) { act(.takes(machine: card.id, jobs: $0)) }
                Text("Takes new jobs")
                Spacer()
                if card.canRemove {
                    Button("Remove") { act(.remove(machine: card.id)) }
                        .buttonStyle(PlainButton()).disabled(!card.busy.isEmpty)
                        .accessibilityLabel("Remove \(card.name)")
                }
            }
        }
        .padding(.horizontal, 20)
        .padding(.vertical, 16)
        .background(Palette.panel, in: .rect(cornerRadius: 10))
        .overlay(RoundedRectangle(cornerRadius: 10).strokeBorder(Palette.line))
    }

    private func part(_ title: String, hint: String = "", @ViewBuilder _ content: () -> some View) -> some View {
        VStack(alignment: .leading, spacing: 10) {
            Palette.line.frame(height: 1)
            HStack {
                Text(title).font(.strong)
                Spacer()
                Text(hint).font(.small).foregroundStyle(Palette.dim)
            }
            content()
        }
    }

    private func setting(_ name: String, _ text: String, @ViewBuilder _ control: () -> some View) -> some View {
        HStack(spacing: 8) {
            Text(name).frame(width: 62, alignment: .leading)
            Text(text).font(.small).foregroundStyle(Palette.dim)
            Spacer()
            control()
        }
        .frame(minHeight: 28)
    }

    private func toggle(_ label: String, on: Bool, set: @escaping (Bool) -> Void) -> some View {
        Toggle(label, isOn: Binding(get: { on }, set: { set($0) })).toggleStyle(.switch).labelsHidden().tint(Palette.accent)
    }
}

/// A bar with a handle: the handle is the limit for COMSOL, the fill is what is in use.
private struct LimitBar: View {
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
                    Color(hex: 0x1c232e)
                    Color(hex: 0x24486d).frame(width: limit)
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
                .frame(height: 20)
                .clipShape(.rect(cornerRadius: 5))
                .overlay(alignment: .leading) { Capsule().fill(.white).frame(width: 4, height: 26).offset(x: limit - 2) }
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
private struct KeepField: View {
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
