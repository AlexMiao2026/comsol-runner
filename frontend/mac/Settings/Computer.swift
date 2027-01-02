import Backend
import Shared
import SwiftUI

struct Computer: View {
    let card: Card
    let intervals: [UInt8]
    let codes: CodeSettings?
    @State private var preview: (limit: Limit, value: UInt32)?
    let act: (SettingsIntent) -> Void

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
                limitBar(card.coreGauge)
                limitBar(card.budgetGauge)
                Divider()
                HStack {
                    Text("Physical RAM protection").font(.strong)
                    Spacer()
                    Text(card.ram.usage)
                    Text([card.ram.percent, card.ram.pressure].filter { !$0.isEmpty }.joined(separator: " · "))
                        .foregroundStyle(card.ram.tone.color)
                }.font(.small)
                LazyVGrid(columns: [GridItem(.adaptive(minimum: 130), alignment: .leading)], spacing: 8) {
                    Text(card.normal)
                    ForEach(card.bands, id: \.limit) { band in
                        HStack(spacing: 4) {
                            Capsule().fill(markerColor(band.limit)).frame(width: 3, height: 16)
                            Text("\(band.name) >")
                            LimitInput(name: band.name, value: band.value, maximum: 100,
                                       ink: markerColor(band.limit), preview: { value in
                                preview = value.map { (band.limit, $0) }
                            }) {
                                act(.limit(machine: card.id, limit: band.limit, value: $0))
                            }
                            Text("%")
                        }
                    }
                }.font(.small).padding(9).background(Palette.raised, in: .rect(cornerRadius: 8))
                Text(card.pressureHelp).font(.small).foregroundStyle(Palette.dim)
            }
            settingsGroup("Scheduling", "waveform.path.ecg") {
                preferenceRow("Accept new jobs", "Current jobs keep running when paused.") {
                    settingsToggle("Accept new jobs", card.takesJobs) { act(.takes(machine: card.id, jobs: $0)) }
                }
                preferenceRow("GPU", card.gpu.text) {
                    if card.gpu.usable {
                        settingsToggle("COMSOL may use the GPU", card.gpu.allowed) { act(.gpu(machine: card.id, allowed: $0)) }
                    }
                }
                preferenceRow("Keep disk space free", "Minimum free space before starting a job") {
                    KeepField(gb: card.disk.keep) { act(.keep(machine: card.id, gb: $0)) }
                }
                if let commit = card.resources.commitFree {
                    preferenceRow("Windows Commit", "\(commit.text) free of \(card.resources.commitTotal)") {
                        Text(card.resources.commitStatus).font(.small).foregroundStyle(commit.tone.color)
                    }
                }
            }
            settingsGroup("Memory recording", "waveform.path.ecg") {
                preferenceRow("Record memory use and pressure", card.recordingHint) {
                    settingsToggle("Record memory use and pressure", card.recording) {
                        act(.record(machine: card.id, enabled: $0, interval: card.interval))
                    }
                }
                preferenceRow("Sample interval", "Time between saved readings.") {
                    Picker("Sample interval", selection: Binding(get: { card.interval }, set: {
                        act(.record(machine: card.id, enabled: card.recording, interval: $0))
                    })) {
                        ForEach(intervals, id: \.self) { seconds in Text("\(seconds) s").tag(seconds) }
                    }
                    .labelsHidden().pickerStyle(.segmented).frame(width: 164).disabled(!card.recording)
                }
            }
            connection
        }
    }

    private func limitBar(_ gauge: LimitGauge) -> some View {
        LimitBar(card: card, gauge: gauge, preview: preview) {
            act(.drag(machine: card.id, limit: gauge.limit, value: $0))
        } drop: {
            act(.limit(machine: card.id, limit: gauge.limit, value: $0))
        }
    }

    private var connection: some View {
        VStack(spacing: 0) {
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
            if let codes {
                MachineCodeField(card: card, hint: codes.machineHelp, act: act).id(card.code)
            }
        }
    }

    private var metrics: some View {
        HStack(alignment: .top, spacing: 0) {
            let usage = card.resources
            metric("CPU used", "cpu", Palette.accent, usage.cpu, "System use")
            if let gpu = usage.gpu {
                metric("GPU used", "display", Palette.ok, gpu, "System use")
            }
            let ram = card.ram
            metric("RAM used", "memorychip", Palette.priorityHigh, ram.usage,
                   ram.pressure.isEmpty ? ram.percent : "\(ram.percent) · \(ram.pressure) pressure",
                   hintColor: ram.tone.color)
                .help(ram.about)
            metric("Disk free", "internaldrive", Palette.ok, usage.diskFree, "of \(usage.diskTotal)")
        }
    }

    private func metric(_ name: String, _ icon: String, _ color: Color, _ value: String, _ hint: String,
                        hintColor: Color = Palette.dim) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            Label(name, systemImage: icon).foregroundStyle(color)
            Text(value).font(.system(size: 16, weight: .semibold)).lineLimit(1).minimumScaleFactor(0.75)
            Text(hint).font(.small).foregroundStyle(hintColor)
        }
        .padding(.horizontal, 12).frame(maxWidth: .infinity, minHeight: 92)
        .overlay(alignment: .top) { Palette.line.frame(height: 1) }
        .overlay(alignment: .leading) { Palette.line.frame(width: 1) }
    }
}
