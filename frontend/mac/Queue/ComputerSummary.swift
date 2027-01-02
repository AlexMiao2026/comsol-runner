import Backend
import Shared
import SwiftUI

struct ComputerSummary: View {
    let lane: Lane
    let height: Int
    @State private var hovering = false
    private var usage: ResourceUsage { lane.resources }

    var body: some View {
        VStack(alignment: .leading, spacing: 5) {
            HStack(spacing: 5) {
                Image(systemName: lane.system.symbol).foregroundStyle(Palette.accent)
                Text(lane.name).font(.strong).lineLimit(1)
                Spacer(minLength: 0)
                if let state = usage.status {
                    Text("● \(state.text)").foregroundStyle(state.tone.color).fixedSize()
                }
            }
            .frame(height: 18)
            ForEach(lane.meters.prefix { Int($0.minHeight) <= height }, id: \.kind) { reading in
                meter(reading)
            }
            if !usage.online && !lane.closed.isEmpty {
                Text(lane.closed).foregroundStyle(lane.closedTone.color)
            }
        }
        .font(.system(size: 11.5).monospacedDigit())
        .contentShape(.rect)
        .onHover { hovering = $0 }
        .accessibilityElement(children: .combine)
        .overlay(alignment: .topLeading) {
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

    private func meter(_ reading: LaneMeter) -> some View {
        let color: Color = switch reading.kind {
        case .cpu: Palette.accent
        case .ram: Palette.priorityHigh
        case .disk: Palette.priorityMid
        case .gpu: Palette.ok
        case .commit: Palette.priorityLow
        }
        return VStack(spacing: 2) {
            HStack(spacing: 3) {
                Text(reading.label).fontWeight(.semibold).foregroundStyle(color)
                Spacer(minLength: 0)
                Text(reading.value).fontWeight(.semibold)
            }.frame(height: 15)
            GeometryReader { box in
                Palette.hover
                color.frame(width: box.size.width * reading.fill)
            }.frame(height: 3).clipShape(.capsule)
            HStack(spacing: 3) {
                Text(reading.caption).foregroundStyle(Palette.dim)
                Spacer(minLength: 0)
                Text(reading.pressure.text).foregroundStyle(reading.pressure.tone.color)
            }.font(.system(size: 11).monospacedDigit()).frame(height: 14)
        }.lineLimit(1).frame(maxWidth: .infinity)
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
                pair("Booked by jobs", lane.coreUsage)
                pair("Disk free", "\(usage.diskFree) of \(usage.diskTotal)")
                if let free = usage.commitFree {
                    pair("Commit free", "\(free.text) of \(usage.commitTotal)")
                }
                ForEach(lane.meters.filter { Int($0.minHeight) > height }, id: \.kind) { m in
                    pair(m.caption, m.pressure.text, m.pressure.tone.color)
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
