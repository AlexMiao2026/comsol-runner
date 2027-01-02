import Backend
import Shared
import SwiftUI

enum ComputerTab: String, CaseIterable {
    case resources = "Resources", memory = "Memory", connection = "Connection"
}

struct Computer: View {
    let card: Card
    let intervals: [UInt8]
    let codes: CodeSettings?
    @Binding var tab: ComputerTab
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
            HStack(spacing: 20) {
                ForEach(ComputerTab.allCases, id: \.self) { item in
                    Button(item.rawValue) { tab = item }
                        .buttonStyle(.plain).font(.strong)
                        .foregroundStyle(item == tab ? Palette.accent : Palette.dim)
                        .padding(.vertical, 11)
                        .overlay(alignment: .bottom) { if item == tab { Palette.accent.frame(height: 2) } }
                        .accessibilityAddTraits(item == tab ? .isSelected : [])
                }
            }.padding(.horizontal, 18)
            switch tab {
            case .resources: resources
            case .memory: memory
            case .connection: connection
            }
        }
    }

    private var resources: some View {
        VStack(spacing: 0) {
            settingsGroup("Resource limits", "slider.horizontal.3") {
                limitBar(card.coreGauge)
                preferenceRow("Memory budget", card.budgetSummary) {
                    Button("Edit budget") { tab = .memory }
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
            settingsGroup("Scheduling", "waveform.path.ecg") {
                preferenceRow("Accept new jobs", "Current jobs keep running when paused.") {
                    settingsToggle("Accept new jobs", card.takesJobs) { act(.takes(machine: card.id, jobs: $0)) }
                }
            }
        }
    }

    private func limitBar(_ gauge: LimitGauge) -> some View {
        LimitBar(gauge: gauge) { act(.drag(machine: card.id, limit: gauge.limit, value: $0)) } drop: {
            act(.limit(machine: card.id, limit: gauge.limit, value: $0))
        }
    }

    private var memory: some View {
        VStack(spacing: 0) {
            settingsGroup("Scheduling budget", "slider.horizontal.3") {
                limitBar(card.budgetGauge)
                HStack {
                    Text(card.booked).font(.strong).foregroundStyle(Palette.accent)
                    Spacer()
                    Text(card.remaining)
                }.monospacedDigit()
                Text(card.limitsHelp).font(.small).foregroundStyle(Palette.dim)
            }
            settingsGroup("Physical RAM protection", "memorychip") {
                Grid(alignment: .leading, horizontalSpacing: 16, verticalSpacing: 8) {
                    pressure("RAM used", card.ram.usage, card.ram.pressure, card.ram.tone)
                }
                limitBar(card.stopGauge)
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
                Text(card.pressureHelp).font(.small).foregroundStyle(Palette.dim)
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
        }
    }

    private func pressure(_ label: String, _ text: String, _ status: String, _ tone: Tone) -> some View {
        GridRow {
            Text(label).foregroundStyle(Palette.dim)
            Text(text).font(.strong).frame(maxWidth: .infinity, alignment: .center)
            Text(status.isEmpty ? "—" : "● \(status)").font(.small).foregroundStyle(tone.color)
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
            metric("CPU used", "cpu", Palette.accent, usage.cpu, "System use", usage.cpuFill)
            if let gpu = usage.gpu {
                metric("GPU used", "display", Palette.ok, gpu, "System use", usage.gpuFill)
            }
            let ram = card.ram
            metric("RAM used", "memorychip", Palette.priorityHigh, ram.usage,
                   ram.pressure.isEmpty ? ram.percent : "\(ram.percent) · \(ram.pressure) pressure",
                   card.ramFill, hintColor: ram.tone.color)
                .help(ram.about)
            metric("Disk free", "internaldrive", Palette.ok, usage.diskFree, "of \(usage.diskTotal)", usage.diskFill)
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
