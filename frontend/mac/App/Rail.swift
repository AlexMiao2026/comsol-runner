import Backend
import Shared
import SwiftUI

struct Rail: View, Equatable {
    // Timeline ticks do not change navigation or the ten-second history buckets.
    nonisolated static func == (a: Self, b: Self) -> Bool {
        a.compact == b.compact && a.locked == b.locked && a.view.tabs == b.view.tabs &&
        a.view.sidebar == b.view.sidebar && a.view.clock == b.view.clock &&
        a.view.example == b.view.example && a.view.lost == b.view.lost
    }

    let view: WindowView
    let compact: Bool
    let locked: Bool
    let toggle: () -> Void
    let send: (Intent) -> Void

    private var symbols: [PageName: String] {
        [.queue: "square.grid.2x2", .jobs: "list.bullet", .projects: "folder.badge.gearshape", .files: "folder", .settings: "gearshape"]
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            HStack(spacing: 8) {
                if !compact {
                    Image(systemName: "square.3.layers.3d").font(.title2).foregroundStyle(Palette.accent)
                    Text("COMSOL runner").font(.system(size: 15, weight: .semibold))
                    Spacer()
                }
                if !locked {
                    Button { toggle() } label: {
                        Image(systemName: "sidebar.left").frame(width: 26, height: 28).contentShape(.rect)
                    }
                    .help(compact ? "Expand sidebar" : "Collapse sidebar")
                    .accessibilityLabel(compact ? "Expand sidebar" : "Collapse sidebar")
                } else {
                    Image(systemName: "square.3.layers.3d").foregroundStyle(Palette.accent)
                }
            }.frame(maxWidth: .infinity).padding(.horizontal, compact ? 0 : 6)
            Button { send(.preferences(machine: nil)) } label: {
                if compact {
                    Image(systemName: "memorychip").frame(maxWidth: .infinity).frame(height: 36).contentShape(.rect)
                } else {
                    MiniChart(data: view.sidebar).equatable()
                }
            }
            .help("Memory recording settings")
            .accessibilityLabel("Memory recording settings")
            ScrollView {
                VStack(alignment: .leading, spacing: 4) {
                    caption("Workspace")
                    ForEach(view.tabs, id: \.page) { tab in
                        entry(tab.choice.name, symbol: symbols[tab.page]!, selected: tab.choice.picked) {
                            send(.show(page: tab.page))
                        }
                    }
                    caption("Computers").padding(.top, 14)
                    ForEach(view.sidebar.computers, id: \.id) { machine in
                        entry(machine.name, symbol: machine.system == .mac ? "laptopcomputer" : "desktopcomputer",
                              machine: machine) { send(.preferences(machine: machine.id)) }
                    }
                }
            }
            .scrollBounceBehavior(.basedOnSize)
            if !compact {
                HStack(spacing: 6) {
                    Circle().fill(view.lost == nil ? Palette.ok : Palette.bad).frame(width: 7, height: 7)
                    Text(view.example ? "Preview · Sample data" : view.clock).lineLimit(1)
                }.font(.small).padding(.horizontal, 6)
            }
        }
        .buttonStyle(.plain)
        .padding(.horizontal, compact ? 8 : 12).padding(.vertical, 16)
        .frame(width: compact ? 58 : Metrics.rail)
        .background(Palette.sidebar)
        .overlay(alignment: .trailing) { Palette.line.frame(width: 1) }
    }

    @ViewBuilder private func caption(_ label: String) -> some View {
        if !compact {
            Text(label).font(.small).foregroundStyle(Palette.dim).padding(.horizontal, 9).padding(.bottom, 5)
        }
    }

    private func entry(_ name: String, symbol: String, selected: Bool = false,
                       machine: SideComputer? = nil, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            HStack(spacing: 9) {
                Image(systemName: symbol).frame(width: 18)
                    .foregroundStyle(selected ? Palette.accent : Palette.dim)
                if !compact {
                    Text(name).lineLimit(1).font(selected ? .strong : .page)
                    Spacer(minLength: 0)
                    if let machine {
                        Text(machine.connection).foregroundStyle(Palette.dim).font(.small)
                        Circle().fill(machine.online ? Palette.ok : Palette.warn).frame(width: 7, height: 7)
                    }
                }
            }
            .padding(.horizontal, compact ? 0 : 10)
            .frame(maxWidth: .infinity, minHeight: 36)
            .background(selected ? Palette.raised : .clear, in: .rect(cornerRadius: 9))
            .contentShape(.rect)
        }
        .accessibilityLabel(name).help(name)
        .accessibilityAddTraits(selected ? .isSelected : [])
    }
}

private struct MiniChart: View, Equatable {
    let data: Sidebar
    private func tint(_ index: Int) -> Color { [Palette.priorityHigh, Palette.accent, Palette.ok, Palette.priorityMid][index % 4] }
    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack { Text("Memory use").bold(); Spacer(); Image(systemName: "arrow.up.right") }
            Text(data.recording).font(.small).foregroundStyle(Palette.dim)
            Canvas { context, size in
                for (i, computer) in data.computers.enumerated() {
                    var path = Path()
                    var drawing = false
                    for (x, value) in computer.peaks.enumerated() {
                        guard let value else { drawing = false; continue }
                        let p = CGPoint(x: CGFloat(x) * size.width / 89, y: (1 - CGFloat(value) / 100) * size.height)
                        if drawing { path.addLine(to: p) } else { path.move(to: p) }
                        drawing = true
                    }
                    context.stroke(path, with: .color(tint(i)), lineWidth: 1.5)
                }
            }.frame(height: 53)
            ForEach(Array(data.computers.enumerated()), id: \.element.id) { i, machine in
                HStack {
                    RoundedRectangle(cornerRadius: 2).fill(tint(i)).frame(width: 8, height: 8)
                    Text(machine.name).lineLimit(1)
                    Spacer()
                    Text(machine.usage).bold()
                }.font(.small)
            }
        }
        .padding(13).background(Palette.panel, in: .rect(cornerRadius: 14))
    }
}
