import Backend
import Shared
import SwiftUI

private enum Selection: Hashable {
    case computer(String), recording, timeline, projectCodes, machineCodes
}

public struct SettingsPage: View {
    let view: SettingsView
    let timelineOptions: TimelineOptions
    let timeline: (QueueIntent) -> Void
    let act: (SettingsIntent) -> Void
    @State private var selection: Selection?

    public init(view: SettingsView, timelineOptions: TimelineOptions, timeline: @escaping (QueueIntent) -> Void,
                act: @escaping (SettingsIntent) -> Void) {
        self.view = view
        self.timelineOptions = timelineOptions
        self.timeline = timeline
        self.act = act
        _selection = State(initialValue: view.recordingFocus ? .recording : view.focus.map(Selection.computer))
    }

    private var selected: Selection {
        let first = view.cards.first.map { Selection.computer($0.id) } ?? .recording
        guard let selection else { return first }
        if case .computer(let id) = selection, !view.cards.contains(where: { $0.id == id }) { return first }
        if view.codes == nil && (selection == .projectCodes || selection == .machineCodes) { return first }
        return selection
    }

    public var body: some View {
        GeometryReader { box in
            HStack(spacing: Metrics.gapPage) {
                sidebar.frame(width: min(350, max(270, box.size.width * 0.30)))
                    .clipShape(.rect(cornerRadius: Metrics.radius))
                ScrollView {
                    if let form = view.add {
                        AddComputer(form: form, act: act).padding(18)
                    } else {
                        details
                    }
                }
                .id(selected)
                    .background(Palette.panel).clipShape(.rect(cornerRadius: Metrics.radius))
                .frame(maxWidth: .infinity)
            }
        }
    }

    private var sidebar: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 0) {
                heading("Computers")
                ForEach(view.cards, id: \.id) { card in
                    row(.computer(card.id), card.name, card.system.symbol, status: card.status)
                }
                Button { act(.adding(open: true)) } label: {
                    Label("Add a computer", systemImage: "plus")
                        .frame(maxWidth: .infinity, alignment: .leading).padding(14).contentShape(.rect)
                }
                .buttonStyle(.plain).foregroundStyle(Palette.accent)
                heading("Preferences")
                row(.recording, "Memory recording", "memorychip")
                row(.timeline, "Timeline", "chart.bar.xaxis")
                if view.codes != nil {
                    row(.projectCodes, "Project codes", "folder")
                    row(.machineCodes, "Machine codes", "desktopcomputer")
                }
            }
        }
        .disabled(view.add != nil)
        .background(Palette.panel)
    }

    private func heading(_ name: String) -> some View {
        Text(name).font(.small.weight(.semibold)).foregroundStyle(Palette.dim)
            .padding(.horizontal, 14).frame(height: 36)
    }

    private func row(_ key: Selection, _ name: String, _ icon: String, status: Remark? = nil) -> some View {
        let picked = view.add == nil && selected == key
        return Button { selection = key } label: {
            HStack(spacing: 10) {
                Image(systemName: icon).font(.system(size: 16)).frame(width: 24).foregroundStyle(Palette.accent)
                VStack(alignment: .leading, spacing: 3) {
                    Text(name).font(.strong)
                    if let status { Text(status.text).font(.small).foregroundStyle(status.tone.color) }
                }
                Spacer()
                if status == nil { Image(systemName: "chevron.right").foregroundStyle(Palette.dim) }
            }
            .padding(.horizontal, 14).padding(.vertical, 10).frame(minHeight: 42)
            .background(picked ? Palette.ok.on(Palette.panel, 0.14) : Color.clear)
            .overlay(alignment: .leading) { if picked { Palette.ok.frame(width: 3) } }
            .overlay(alignment: .bottom) { Palette.line.frame(height: 1) }
            .contentShape(.rect)
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(picked ? .isSelected : [])
    }

    @ViewBuilder private var details: some View {
        switch selected {
        case .computer(let id):
            if let card = view.cards.first(where: { $0.id == id }) {
                Computer(card: card, summary: view.summary, act: act) { selection = .recording }
            }
        case .projectCodes:
            if let codes = view.codes {
                VStack(alignment: .leading, spacing: 0) {
                    title("Project codes", codes.projectHelp)
                    RegisterProject(act: act)
                    settingsGroup("Registered projects", "folder") {
                        ForEach(codes.projects, id: \.code) { project in
                            HStack {
                                Text(project.code).font(.strong)
                                Spacer()
                                Text(project.name)
                            }
                            .textSelection(.enabled).frame(minHeight: 42)
                        }
                    }
                }
            }
        case .machineCodes:
            if let codes = view.codes {
                VStack(alignment: .leading, spacing: 0) {
                    title("Machine codes", codes.machineHelp)
                    ForEach(view.cards, id: \.id) { card in
                        MachineCodeField(card: card, act: act).id(card.code)
                    }
                }
            }
        case .recording:
            VStack(alignment: .leading, spacing: 0) {
                title("Memory recording", view.summary)
                settingsGroup("History", "memorychip") {
                    preferenceRow("Record memory use and pressure", "Collect samples while the engine is running.") {
                        settingsToggle("Record memory use and pressure", view.recording) {
                            act(.record(enabled: $0, interval: view.interval))
                        }
                    }
                    preferenceRow("Sample interval", "Time between system measurements") {
                        Picker("Sampling interval", selection: Binding(get: { view.interval }, set: {
                            act(.record(enabled: view.recording, interval: $0))
                        })) {
                            ForEach(Array(view.intervals), id: \.self) { interval in
                                Text("\(interval) s").tag(interval)
                            }
                        }
                        .labelsHidden().pickerStyle(.segmented).frame(width: 164)
                    }
                    ramToggle
                }
                settingsGroup("Pressure levels", "waveform.path.ecg") {
                    Text("Pressure follows available physical RAM. On Windows the lower of available RAM and remaining commit capacity counts, both measured as percentages.")
                        .font(.small).foregroundStyle(Palette.dim)
                    ForEach(view.levels, id: \.name) { level in
                        HStack {
                            Circle().fill(level.tone.color).frame(width: 8, height: 8)
                            Text(level.name)
                            Spacer()
                            Text(level.detail).foregroundStyle(Palette.dim)
                        }.frame(minHeight: 32)
                    }
                }
            }
        case .timeline:
            VStack(alignment: .leading, spacing: 0) {
                title("Timeline", "View preferences")
                settingsGroup("Display", "chart.bar.xaxis") {
                    preferenceRow("Time range", "Choose how much history to show.") {
                        TimelineMenu(options: timelineOptions, act: timeline)
                    }
                    ramToggle
                    preferenceRow("Show next up", "Show eligible jobs for each computer.") {
                        settingsToggle("Show next up", timelineOptions.showNext) { timeline(.showNext(enabled: $0)) }
                    }
                    preferenceRow("Compress idle", "Shorten gaps between runs.") {
                        settingsToggle("Compress idle", timelineOptions.compressIdle) { timeline(.compressIdle(enabled: $0)) }
                    }
                }
            }
        }
    }

    private var ramToggle: some View {
        preferenceRow("Show RAM bars", "Align memory use with the run timeline.") {
            settingsToggle("Show RAM bars", timelineOptions.showRam) { timeline(.showRam(enabled: $0)) }
        }
    }

    private func title(_ name: String, _ hint: String) -> some View {
        VStack(alignment: .leading, spacing: 3) {
            Text(name).font(.system(size: 18, weight: .semibold))
            Text(hint).font(.small).foregroundStyle(Palette.dim)
        }.padding(18)
    }
}

@MainActor
func settingsGroup<Content: View>(_ title: String, _ icon: String, @ViewBuilder content: () -> Content) -> some View {
    VStack(alignment: .leading, spacing: 9) {
        Label(title, systemImage: icon).font(.strong).foregroundStyle(Palette.accent)
        content()
    }
    .frame(maxWidth: .infinity, alignment: .leading)
    .padding(.horizontal, 18).padding(.vertical, 14)
    .overlay(alignment: .top) { Palette.line.frame(height: 1) }
}

@MainActor
func preferenceRow<Content: View>(_ title: String, _ hint: String, @ViewBuilder control: () -> Content) -> some View {
    HStack(spacing: 12) {
        VStack(alignment: .leading, spacing: 3) {
            Text(title).font(.strong)
            Text(hint).font(.small).foregroundStyle(Palette.dim)
        }
        Spacer()
        control()
    }
    .frame(minHeight: 42)
}

@MainActor
func settingsToggle(_ label: String, _ on: Bool, set: @escaping (Bool) -> Void) -> some View {
    Toggle(label, isOn: Binding(get: { on }, set: { set($0) })).toggleStyle(.switch).labelsHidden().tint(Palette.ok)
}
