import Backend
import Shared
import SwiftUI

struct Computer: View {
    let card: Card
    let summary: String
    let act: (SettingsIntent) -> Void
    let configure: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 12) {
                Image(systemName: card.system.symbol).font(.system(size: 23)).foregroundStyle(Palette.accent)
                VStack(alignment: .leading, spacing: 3) {
                    HStack {
                        Text(card.name).font(.system(size: 18, weight: .semibold))
                        Text(card.status.text).font(.small).foregroundStyle(card.status.tone.color)
                    }
                    Text(card.about).font(.small).foregroundStyle(Palette.dim)
                }
                Spacer()
                if let helper = card.helper {
                    HelperButton(helper) { act(.helper(machine: card.id, connect: $0)) }
                }
            }
            .padding(18)
            metrics
            settingsGroup("Resource limits", "slider.horizontal.3") {
                Text(card.commit.text).font(.small).foregroundStyle(card.commit.tone.color)
                ForEach(card.gauges, id: \.limit) { gauge in
                    LimitBar(gauge: gauge) { act(.drag(machine: card.id, limit: gauge.limit, value: $0)) } drop: {
                        act(.limit(machine: card.id, limit: gauge.limit, value: $0))
                    }
                }
                HStack(spacing: 12) {
                    Text(card.normal)
                    ForEach(card.bands, id: \.limit) { band in
                        HStack(spacing: 4) {
                            Text("\(band.name) >")
                            LimitInput(name: band.name, value: band.value, maximum: 100) {
                                act(.limit(machine: card.id, limit: band.limit, value: $0))
                            }
                            Text("%")
                        }
                    }
                }.font(.small)
                Text(card.limitsHelp).font(.small).foregroundStyle(Palette.dim)
                preferenceRow("GPU", card.gpu.text) {
                    if card.gpu.usable {
                        settingsToggle("COMSOL may use the GPU", card.gpu.allowed) { act(.gpu(machine: card.id, allowed: $0)) }
                    }
                }
                preferenceRow("Keep disk space free", "Minimum free space before starting a job") {
                    KeepField(gb: card.disk.keep) { act(.keep(machine: card.id, gb: $0)) }
                }
            }
            settingsGroup("Scheduling", "waveform.path.ecg") {
                preferenceRow("Accept new jobs", "Current jobs keep running when paused.") {
                    settingsToggle("Accept new jobs", card.takesJobs) { act(.takes(machine: card.id, jobs: $0)) }
                }
                preferenceRow("Memory recording", summary) {
                    Button("Configure", action: configure).buttonStyle(PlainButton())
                }
            }
            settingsGroup("Connection", "network") {
                ForEach(card.connection, id: \.name) { fact in
                    HStack {
                        Text(fact.name).frame(width: 120, alignment: .leading).foregroundStyle(Palette.dim)
                        if let field = fact.field {
                            ConnectionField(label: fact.name, value: fact.value) {
                                act(.edit(machine: card.id, field: field, value: $0))
                            }
                        } else {
                            Text(fact.value).textSelection(.enabled)
                        }
                    }
                }
                HStack {
                    Button(card.busy.isEmpty ? "Check" : card.busy) { act(.check(machine: card.id)) }
                    Spacer()
                    if card.canRemove {
                        Button("Remove") { act(.remove(machine: card.id)) }
                            .accessibilityLabel("Remove \(card.name)")
                    }
                }.buttonStyle(PlainButton())
            }
            .disabled(!card.busy.isEmpty)
        }
    }

    private var metrics: some View {
        HStack(alignment: .top, spacing: 0) {
            let usage = card.resources
            metric("CPU", "cpu", Palette.accent, usage.cpu, "System use", usage.cpuFill)
            if let gpu = usage.gpu {
                metric("GPU", "display", Palette.ok, gpu, "System use", usage.gpuFill)
            }
            let ram = card.ram
            metric("RAM used", "memorychip", Palette.priorityHigh, ram.usage,
                   ram.pressure.isEmpty ? ram.percent : "\(ram.percent) · \(ram.pressure) pressure",
                   card.ramFill, hintColor: ram.tone.color)
                .help(ram.about)
            metric("Disk", "internaldrive", Palette.ok, card.disk.text, "Space in use", card.disk.used)
        }
    }

    private func metric(_ name: String, _ icon: String, _ color: Color, _ value: String, _ hint: String,
                        _ fill: Double, hintColor: Color = Palette.dim) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            Label(name, systemImage: icon).foregroundStyle(color)
            Text(value).font(.system(size: 16, weight: .semibold)).lineLimit(1).minimumScaleFactor(0.75)
            Text(hint).font(.small).foregroundStyle(hintColor)
            GeometryReader { box in
                Palette.hover
                color.frame(width: box.size.width * fill)
            }
            .frame(height: 5).clipShape(.capsule).accessibilityHidden(true)
        }
        .padding(.horizontal, 12).frame(maxWidth: .infinity, minHeight: 106)
        .overlay(alignment: .top) { Palette.line.frame(height: 1) }
        .overlay(alignment: .leading) { Palette.line.frame(width: 1) }
    }
}
