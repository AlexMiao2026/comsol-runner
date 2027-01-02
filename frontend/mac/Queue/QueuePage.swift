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
    @State private var summaryHeight: CGFloat = 0
    @State private var toolbarHeight: CGFloat = 0
    @State private var pagePosition = ScrollPosition(edge: .top)
    @State private var pageOffset: CGFloat = 0
    private let minimumListHeight: CGFloat = 170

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
                    VStack(spacing: area.size.height < 740 ? 6 : 10) {
                        HStack {
                            Text("Queen").font(.system(size: 24, weight: .semibold))
                            Spacer()
                            Button(view.paused ? "Resume queue" : "Pause queue",
                                   systemImage: view.paused ? "play.fill" : "pause.fill") {
                                act(.pause(paused: !view.paused))
                            }
                            .buttonStyle(PlainButton())
                            .foregroundStyle(view.paused ? Palette.warn : Palette.text)
                            .help(view.paused ? view.finish : "Start nothing new. Running jobs go on.")
                        }
                        ViewThatFits(in: .horizontal) {
                            HStack {
                                timelineHeading
                                Spacer()
                                TimelineControls(schedule: view.schedule, options: options, act: act)
                            }
                            VStack(alignment: .leading, spacing: 6) {
                                timelineHeading
                                TimelineControls(schedule: view.schedule, options: options, act: act)
                            }
                        }
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .padding(.horizontal, 18).padding(.vertical, 9)
                        .background(Palette.panel, in: .rect(topLeadingRadius: 16, topTrailingRadius: 16))
                    }
                    .padding(.top, 12)
                    .onGeometryChange(for: CGFloat.self, of: \.size.height) { summaryHeight = $0 }
                    ScheduleView(schedule: view.schedule, options: options, hovered: $hovered, width: area.size.width,
                                 available: area.size.height - toolbarHeight - summaryHeight - minimumListHeight - 12,
                                 inspect: { jobs(.inspect(id: $0)) }, act: act) { delta in
                        let overflow = headerHeight + minimumListHeight - area.size.height
                        guard overflow > 0 else { return false }
                        pagePosition.scrollTo(y: min(overflow, max(0, pageOffset - delta)))
                        return true
                    }
                    .padding(.horizontal, 20)
                    .background(Palette.panel, in: .rect(bottomLeadingRadius: 16, bottomTrailingRadius: 16))
                    .padding(.bottom, 12)
                    toolbar(compact: area.size.width < 1100)
                        .padding(.horizontal, 16).padding(.vertical, 7)
                        .background(Palette.panel, in: .rect(topLeadingRadius: 16, topTrailingRadius: 16))
                        .onGeometryChange(for: CGFloat.self, of: \.size.height) { toolbarHeight = $0 }
                }
                .onGeometryChange(for: CGFloat.self, of: \.size.height) { headerHeight = $0 }
                JobList(view: view, columns: columns, hovered: $hovered, position: $waitingPosition, jobs: jobs, act: act)
                    .equatable()
                    .frame(height: max(minimumListHeight, area.size.height - headerHeight))
                    .background(Palette.panel)
            }
            .scrollBounceBehavior(.basedOnSize)
            .scrollPosition($pagePosition)
            .onScrollGeometryChange(for: CGFloat.self, of: { $0.contentOffset.y }) { _, y in pageOffset = y }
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
                filters(timeline: false)
                Spacer(minLength: 0)
                SearchField(text: view.find, hint: "Find jobs", width: compact ? 116 : 180) { act(.find(text: $0)) }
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

    private var timelineHeading: some View {
        HStack {
            Text("Run timeline").font(.system(size: 15, weight: .semibold)).fixedSize()
            filters(timeline: true)
            SearchField(text: view.timelineFind, hint: "Find runs", width: 132) { act(.timelineFind(text: $0)) }
        }
    }

    @ViewBuilder
    private func filters(timeline: Bool) -> some View {
        let projects = timeline ? view.timelineProjects : view.projects
        let counts = timeline ? view.timelineCounts : view.counts
        let project = projects.first { $0.choice.picked }?.choice.name ?? ""
        let picked = counts.first(where: \.picked)
        let choose: (Look) -> Void = { act(timeline ? .timelineLook(look: $0) : .look(look: $0)) }
        Picker(timeline ? "Timeline project" : "Queue project", selection: Binding(get: { project }, set: { name in
            if name != project { act(timeline ? .timelineProject(name: name) : .project(name: name)) }
        })) {
            Label("All projects", systemImage: "folder").tag("")
            ForEach(projects, id: \.choice.name) { option in
                Text(option.choice.name).tag(option.choice.name)
            }
        }
        .pickerStyle(.menu)
        .labelsHidden()
        .frame(width: 150)
        .help(project.isEmpty ? "Show jobs from all projects" : project)
        Menu {
            Button("All states") {
                if let picked { choose(picked.look) }
            }
            ForEach(counts, id: \.look) { count in
                Button("\(count.word.capitalized) (\(count.jobs))") {
                    if !count.picked { choose(count.look) }
                }
            }
        } label: {
            Text(picked.map { "\($0.word.capitalized) (\($0.jobs))" } ?? "All states")
        }
        .fixedSize()
        .accessibilityLabel(timeline ? "Timeline state" : "Queue state")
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
