import Backend
import Shared
import SwiftUI

/// An open job: its runs, and the parameters, facts and log of one of them.
struct JobDetail: View {
    let job: String
    let archive: Bool
    let detail: Detail
    let hue: Color
    let act: Act

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            if let runs = detail.runs { tiles(runs) }
            if !archive {
                Flow(gap: 10) {
                    ControlStrip(controls: detail.controls, act: act)
                    Button("Show files") { act(.files(job: job)) }.buttonStyle(PlainButton())
                    if detail.facts != nil {
                        Button("Refresh log") { act(.refreshLog) }.buttonStyle(PlainButton())
                    }
                }
            }
            if let facts = detail.facts { FactsView(facts: facts, archive: archive) }
        }
        .padding(.top, 4)
        .padding(.bottom, 16)
        .padding(.leading, 86)
        .padding(.trailing, 20)
    }

    /// Two parameters make a table with one of them on each side.
    @ViewBuilder
    private func tiles(_ runs: Runs) -> some View {
        if runs.columns.isEmpty {
            LazyVGrid(columns: [GridItem(.adaptive(minimum: 98), spacing: 5)], alignment: .leading, spacing: 5) {
                ForEach(runs.tiles, id: \.run) { RunTile(tile: $0, named: true, hue: hue, act: act) }
            }
        } else {
            ScrollView(.horizontal) {
                Grid(horizontalSpacing: 5, verticalSpacing: 5) {
                    GridRow {
                        Text(runs.corner).gridColumnAlignment(.leading)
                        ForEach(runs.columns, id: \.self) { Text($0) }
                    }
                    .font(.small)
                    .foregroundStyle(Palette.dim)
                    ForEach(Array(runs.sides.enumerated()), id: \.offset) { row, side in
                        GridRow {
                            Text(side).font(.small).foregroundStyle(Palette.dim).padding(.trailing, 5)
                            ForEach(runs.tiles[(row * runs.columns.count)..<((row + 1) * runs.columns.count)], id: \.run) {
                                RunTile(tile: $0, named: false, hue: hue, act: act).frame(width: 150)
                            }
                        }
                    }
                }
            }
        }
    }
}

private struct RunTile: View {
    let tile: Tile
    let named: Bool
    let hue: Color
    let act: Act

    var body: some View {
        Button { act(.pick(run: tile.run)) } label: {
            VStack(alignment: named ? .leading : .center, spacing: 0) {
                if named { Text(tile.name).font(.strong) }
                Text(tile.text).font(.small).foregroundStyle(ink)
            }
            .padding(.horizontal, 8)
            .padding(.vertical, 4)
            .frame(maxWidth: .infinity, minHeight: 30, alignment: named ? .leading : .center)
            .background { background }
            .clipShape(.rect(cornerRadius: 6))
            .overlay(RoundedRectangle(cornerRadius: 6).strokeBorder(tile.picked ? .white : tile.warned ? Palette.warn : .clear))
            .contentShape(.rect)
        }
        .buttonStyle(.plain)
        .accessibilityLabel("\(tile.run), \(tile.name), \(tile.text)")
        .accessibilityAddTraits(tile.picked ? .isSelected : [])
    }

    private var ink: Color {
        switch tile.look {
        case .running: tile.warned ? Color(hex: 0xffe0a0) : .white
        case .done: hue.on(.white, 0.22)
        case .failed: Color(hex: 0xffb9b9)
        case .paused: Palette.warn
        case .waiting, .stopped: Palette.dim
        }
    }

    private var background: some View {
        GeometryReader { box in
            switch tile.look {
            case .done: hue.on(Palette.panel, 0.30)
            case .failed: Color(hex: 0x5a1d25)
            case .stopped: Color(hex: 0x232a35)
            case .waiting, .paused: Color(hex: 0x1c232e)
            case .running:
                Color(hex: 0x2b3545)
                hue.on(.black, 0.68).frame(width: box.size.width * CGFloat(tile.percent) / 100)
            }
        }
    }
}

private struct FactsView: View {
    let facts: Facts
    let archive: Bool

    var body: some View {
        HStack(alignment: .top, spacing: 20) {
            part(facts.title) { table(facts.params.map { ($0.name, $0.value) }, strong: true) }
                .frame(maxWidth: 260, alignment: .leading)
            part("Run") {
                table(facts.run.map { ($0.name, $0.value) }, strong: false)
                if let remark = facts.remark { Text(remark.text).foregroundStyle(remark.tone.color).padding(.top, 6) }
            }
            .frame(maxWidth: 420, alignment: .leading)
            if !archive {
                part("Log") {
                    if facts.log.isEmpty {
                        Text("Nothing yet.").foregroundStyle(Palette.dim)
                    } else {
                        ScrollView {
                            Text(facts.log).font(.code).foregroundStyle(Color(hex: 0xc8d2df)).textSelection(.enabled)
                                .frame(maxWidth: .infinity, alignment: .leading)
                        }
                        .frame(height: 155)
                        .padding(.horizontal, 12)
                        .padding(.vertical, 8)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .background(Palette.page, in: .rect(cornerRadius: 6))
                    }
                }
                .frame(minWidth: 270, maxWidth: .infinity, alignment: .leading)
            }
        }
        if !facts.events.isEmpty {
            part("History") {
                Text(facts.events.joined(separator: "\n")).font(.code).textSelection(.enabled)
            }
        }
    }

    private func part(_ title: String, @ViewBuilder _ content: () -> some View) -> some View {
        VStack(alignment: .leading, spacing: 5) {
            Text(title).font(.small.weight(.semibold)).foregroundStyle(Palette.dim)
            content()
        }
    }

    private func table(_ rows: [(name: String, value: String)], strong: Bool) -> some View {
        Grid(alignment: .topLeading, horizontalSpacing: 14, verticalSpacing: 3) {
            ForEach(Array(rows.enumerated()), id: \.offset) { _, row in
                GridRow {
                    Text(row.name).foregroundStyle(Palette.dim)
                    Text(row.value).fontWeight(strong ? .semibold : .regular)
                }
            }
        }
    }
}
