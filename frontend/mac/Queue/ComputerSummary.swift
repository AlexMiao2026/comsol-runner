import Backend
import Shared
import SwiftUI

struct ComputerSummary: View {
    let lane: Lane
    @State private var hovering = false
    private var usage: ResourceUsage { lane.resources }

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            HStack(spacing: 5) {
                Image(systemName: lane.system.symbol).foregroundStyle(Palette.accent)
                Text(lane.name).font(.strong).lineLimit(1)
                Spacer(minLength: 0)
                if let state = usage.status {
                    Text("● \(state.text)").foregroundStyle(state.tone.color).fixedSize()
                }
            }
            if usage.online {
                pair("Booked", lane.coreUsage)
                HStack(spacing: 10) {
                    meter("CPU", usage.cpu, usage.cpuFill, Palette.accent)
                    if let gpu = usage.gpu { meter("GPU", gpu, usage.gpuFill, Palette.ok) }
                }
                meter("RAM \(lane.ram.percent)", lane.ram.usage, lane.ramFill, Palette.priorityHigh)
                pair("RAM pressure", lane.ram.pressure.isEmpty ? "—" : lane.ram.pressure, lane.ram.tone.color)
                pair("Disk free", usage.diskFree)
                if let free = usage.commitFree { pair("Commit free", free.text, free.tone.color) }
            } else if !lane.closed.isEmpty {
                Text(lane.closed).foregroundStyle(lane.closedTone.color)
            }
        }
        .font(.system(size: 11.5).monospacedDigit())
        .contentShape(.rect)
        .onHover { hovering = $0 }
        .accessibilityElement(children: .combine)
        .overlay(alignment: .leading) {
            if hovering, usage.status != nil {
                detail.fixedSize().offset(x: 155).allowsHitTesting(false)
            }
        }
    }

    private func pair(_ label: String, _ value: String, _ color: Color = Palette.text) -> some View {
        HStack(spacing: 3) {
            Text(label).foregroundStyle(Palette.dim)
            Spacer(minLength: 0)
            Text(value).fontWeight(.semibold).foregroundStyle(color)
        }
    }

    private func meter(_ name: String, _ value: String, _ fill: Double, _ color: Color) -> some View {
        VStack(spacing: 3) {
            HStack(spacing: 3) {
                Text(name).foregroundStyle(color)
                Spacer(minLength: 0)
                Text(value).fontWeight(.semibold)
            }
            GeometryReader { box in
                Palette.hover
                color.frame(width: box.size.width * fill)
            }.frame(height: 4).clipShape(.capsule)
        }.frame(maxWidth: .infinity)
    }

    private var detail: some View {
        VStack(alignment: .leading, spacing: 6) {
            pair(lane.name, usage.version, Palette.accent)
            Text(usage.hardware).foregroundStyle(Palette.dim)
            if !lane.closed.isEmpty { Text(lane.closed).foregroundStyle(lane.closedTone.color) }
            if usage.online {
                Divider()
                Grid(alignment: .trailing, horizontalSpacing: 12, verticalSpacing: 4) {
                    GridRow {
                        Text("In use")
                        Text("Jobs")
                        Text("Others")
                        Text("Job limit")
                    }
                        .foregroundStyle(Palette.dim)
                    ForEach(usage.breakdown, id: \.name) { row in
                        GridRow {
                            Text(row.name).gridColumnAlignment(.leading)
                            Text(row.jobs)
                            Text(row.others)
                            Text(row.limit)
                        }
                    }
                }
                Divider()
                pair("Disk free", "\(usage.diskFree) of \(usage.diskTotal)")
                if let free = usage.commitFree {
                    pair("Commit free", "\(free.text) of \(usage.commitTotal)")
                }
                Text(usage.recordingSummary).foregroundStyle(Palette.dim)
            }
        }
        .font(.small.monospacedDigit()).padding(14).frame(width: 292)
        .background(Palette.raised, in: .rect(cornerRadius: 12))
        .overlay { RoundedRectangle(cornerRadius: 12).stroke(Palette.line) }
        .shadow(color: .black.opacity(0.25), radius: 10)
    }
}
