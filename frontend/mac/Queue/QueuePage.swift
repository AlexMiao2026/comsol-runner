import Backend
import Shared
import SwiftUI

typealias Act = JobAction

/// The chart and list share a selection. The Jobs page shows the inspector.
public struct QueuePage: View {
    let view: QueueView
    let options: TimelineOptions
    let jobs: (JobsIntent) -> Void
    let send: (QueueIntent) -> Void
    @State private var hovered: String?
    @State private var moving = false
    @State private var waitingPosition = ScrollPosition(idType: String.self)
    @State private var headerHeight: CGFloat = 0

    public init(view: QueueView, options: TimelineOptions, jobs: @escaping (JobsIntent) -> Void, act: @escaping (QueueIntent) -> Void) {
        self.view = view
        self.options = options
        self.jobs = jobs
        self.send = act
    }

    private func act(_ intent: QueueIntent) {
        if !moving { send(intent) }
    }

    public var body: some View {
        GeometryReader { area in
            ScrollView {
                let columns = JobColumns(width: area.size.width)
                VStack(alignment: .leading, spacing: 0) {
                    ScheduleView(schedule: view.schedule, options: options, hovered: $hovered,
                                 size: area.size, inspect: { jobs(.inspect(id: $0)) }, act: act)
                        .padding(.horizontal, 20)
                    toolbar(compact: area.size.width < 1100)
                        .padding(.horizontal, 16).padding(.vertical, 7)
                        .background(Palette.panel)
                        .overlay(alignment: .top) { Palette.line.frame(height: 1) }
                }
                .onGeometryChange(for: CGFloat.self, of: \.size.height) { headerHeight = $0 }
                JobList(view: view, columns: columns, hovered: $hovered, position: $waitingPosition, jobs: jobs, act: act)
                    .frame(height: max(208, area.size.height - headerHeight))
            }
            .scrollBounceBehavior(.basedOnSize)
        }
        .modifier(QueueMove(preview: view.preview, act: send, moving: $moving, position: $waitingPosition))
        .sheet(isPresented: Binding(get: { view.stop != nil }, set: { if !$0 { act(.cancelStop) } })) {
            if let prompt = view.stop { StopSheet(prompt: prompt, act: act) }
        }
    }

    private func toolbar(compact: Bool) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: compact ? 6 : 10) {
                Text("Job queue").font(.system(size: 14, weight: .semibold))
                    .accessibilityAddTraits(.isHeader).fixedSize()
                Palette.line.frame(width: 1, height: 16)
                counts
                Spacer(minLength: 0)
                projects.frame(width: compact ? 124 : 164)
                SearchField(text: view.find, hint: "Find jobs", width: compact ? 116 : 180) { act(.find(text: $0)) }
                Button(view.paused ? "Resume queue" : "Pause queue", systemImage: view.paused ? "play.fill" : "pause.fill") {
                    act(.pause(paused: !view.paused))
                }
                .buttonStyle(PlainButton())
                .foregroundStyle(view.paused ? Palette.warn : Palette.text)
                .help(view.paused ? view.finish : "Start nothing new. Running jobs go on.")
            }
            if let bulk = view.bulk {
                Flow(gap: 8) {
                    Text(bulk.text).font(.strong).frame(minHeight: 28)
                    ControlStrip(controls: bulk.controls, act: act)
                    Button("Untick all") { act(.tickAll(ticked: false)) }.buttonStyle(PlainButton())
                }
            }
        }
    }

    private var counts: some View {
        HStack(spacing: 2) {
            ForEach(view.counts, id: \.look) { count in
                Button { act(.look(look: count.look)) } label: {
                    HStack(spacing: 4) {
                        Image(systemName: count.look.queueSymbol).foregroundStyle(count.look.queueColor)
                        Text("\(count.jobs)").bold()
                        Text(count.word).foregroundStyle(count.picked ? Palette.text : Palette.dim)
                    }
                    .font(.small.monospacedDigit())
                    .lineLimit(1)
                    .padding(.horizontal, 5)
                    .frame(height: 28)
                    .background(count.picked ? Palette.raised : .clear, in: .rect(cornerRadius: 6))
                    .overlay(RoundedRectangle(cornerRadius: 6).strokeBorder(count.picked ? Palette.accent : .clear))
                    .contentShape(.rect)
                }
                .buttonStyle(.plain)
                .help(count.picked ? "Clear status filter" : "Show only what is \(count.word)")
                .accessibilityAddTraits(count.picked ? .isSelected : [])
            }
        }
    }

    private var projects: some View {
        let picked = view.projects.first { $0.choice.picked }?.choice.name ?? ""
        return Picker("Project", selection: Binding(get: { picked }, set: { name in
            if name != picked { act(.project(name: name)) }
        })) {
            Label("All projects", systemImage: "folder").tag("")
            ForEach(view.projects, id: \.choice.name) { project in
                Text(project.choice.name).tag(project.choice.name)
            }
        }
        .pickerStyle(.menu)
        .labelsHidden()
        .help(picked.isEmpty ? "Show jobs from all projects" : picked)
    }
}

extension Look {
    var queueSymbol: String {
        switch self {
        case .done: "checkmark.circle"
        case .failed: "xmark.circle"
        case .stopped: "stop.circle"
        case .paused: "pause.circle"
        default: symbol
        }
    }

    var queueColor: Color {
        switch self {
        case .running: Palette.accent
        case .waiting: Palette.priorityHigh
        case .paused: Palette.warn
        case .done: Palette.ok
        case .failed: Palette.bad
        case .stopped: Palette.dim
        }
    }
}
