import Backend
import Shared
import SwiftUI

/// An open job: its runs, and the parameters, facts and log of one of them.
struct JobDetail: View {
    let row: Row
    let detail: Detail
    let hue: Color
    let compact: Bool
    let act: JobAction

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            if let runs = detail.runs {
                tiles(runs)
                params
            }
            if !row.archive {
                Flow(gap: 10) {
                    ControlStrip(controls: detail.controls, act: act)
                    Button("Show files") { act(.files(job: row.id)) }.buttonStyle(PlainButton())
                    if detail.facts != nil {
                        Button("Refresh log") { act(.refreshLog) }.buttonStyle(PlainButton())
                    }
                }
            }
            if let facts = detail.facts { FactsView(facts: facts, archive: row.archive, compact: compact, job: detail.controls.target ?? row.displayId).id(detail.controls.target) }
        }
        .padding(.top, 4)
        .padding(.bottom, 16)
    }

    private var params: some View {
        Flow {
            if !row.file.isEmpty { Text(row.file).font(.code).foregroundStyle(Palette.dim).padding(.vertical, 1) }
            ForEach(row.params, id: \.self) { param in
                (Text(param.name.isEmpty ? "" : "\(param.name) ").foregroundStyle(param.varies ? hue.on(.white, 0.25) : Palette.dim) + Text(param.value))
                    .padding(.horizontal, 7)
                    .padding(.vertical, 1)
                    .background(param.varies ? hue.on(Palette.panel, 0.24) : Color(hex: 0x1c232e), in: .rect(cornerRadius: 4))
            }
        }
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
    let act: JobAction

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
    let compact: Bool
    let job: String
    @State private var activity = "Both"

    var body: some View {
        let columns = compact ? AnyLayout(VStackLayout(alignment: .leading, spacing: 12))
                              : AnyLayout(HStackLayout(alignment: .top, spacing: 14))
        VStack(alignment: .leading, spacing: 12) {
            if let remark = facts.remark { Text(remark.text).foregroundStyle(remark.tone.color) }
            columns {
                if let chart = facts.solver {
                    SolverPlot(chart: chart)
                } else {
                    run
                }
                if !facts.params.isEmpty {
                    VStack(alignment: .leading, spacing: 8) {
                        heading(facts.title, "slider.horizontal.3", Palette.priorityHigh)
                        ForEach(facts.params, id: \.self) { param in
                            HStack(alignment: .top) {
                                Text(param.name).foregroundStyle(Palette.dim)
                                Spacer(minLength: 4)
                                Text(param.value).fontWeight(.semibold).multilineTextAlignment(.trailing)
                            }
                            .padding(.bottom, 6)
                            .overlay(alignment: .bottom) { Palette.line.frame(height: 1) }
                        }
                    }
                    .frame(maxWidth: compact ? .infinity : 240, alignment: .leading)
                }
            }
            if facts.solver != nil {
                DisclosureGroup("Run") { runTable.padding(.top, 6) }
            }
            if !archive {
                Palette.line.frame(height: 1)
                HStack {
                    Text("Run details").font(.strong)
                    Text(job).font(.small).foregroundStyle(Palette.dim)
                    Spacer()
                    Picker("Run details", selection: $activity) {
                        Text("Both").tag("Both")
                        Text("History").tag("History")
                        Text("Log").tag("Log")
                    }
                    .labelsHidden().pickerStyle(.segmented).fixedSize()
                }
                Palette.line.frame(height: 1)
                columns {
                    if activity != "Log" { history }
                    if activity != "History" { log }
                }
            }
        }
        .font(.small)
    }

    private var run: some View {
        VStack(alignment: .leading, spacing: 6) {
            heading("Run", "list.bullet.rectangle", Palette.ok)
            runTable
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    private var runTable: some View {
        Grid(alignment: .topLeading, horizontalSpacing: 14, verticalSpacing: 3) {
            ForEach(Array(facts.run.enumerated()), id: \.offset) { _, row in
                GridRow {
                    Text(row.name).foregroundStyle(Palette.dim)
                    Text(row.value)
                }
            }
        }
        .textSelection(.enabled)
    }

    private var history: some View {
        VStack(alignment: .leading, spacing: 9) {
            heading("Run history", "clock.arrow.circlepath", Palette.accent)
            ForEach(Array(facts.events.enumerated()), id: \.offset) { _, event in
                HStack(alignment: .top, spacing: 9) {
                    Circle().fill(Palette.accent).frame(width: 7, height: 7).padding(.top, 4)
                    Text(event).textSelection(.enabled)
                }
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    private var log: some View {
        VStack(alignment: .leading, spacing: 9) {
            heading("Solver log", "terminal", Palette.ok)
            if facts.log.isEmpty {
                Text("Nothing yet.").foregroundStyle(Palette.dim)
            } else {
                ScrollView {
                    Text(facts.log).font(.code).textSelection(.enabled)
                        .frame(maxWidth: .infinity, alignment: .leading)
                }
                .defaultScrollAnchor(.bottom)
                .defaultScrollAnchor(.top, for: .alignment)
                .frame(height: 175)
                .padding(10)
                .background(Color.black.opacity(0.25), in: .rect(cornerRadius: 6))
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    private func heading(_ title: String, _ symbol: String, _ ink: Color) -> some View {
        HStack(spacing: 6) {
            Image(systemName: symbol).foregroundStyle(ink)
            Text(title).font(.strong)
        }
    }
}
