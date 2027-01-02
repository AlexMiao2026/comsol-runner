import Backend
import Shared
import SwiftUI

public struct ProjectsPage: View {
    let view: ProjectsView
    let send: (Intent) -> Void

    public init(view: ProjectsView, send: @escaping (Intent) -> Void) {
        self.view = view
        self.send = send
    }

    private func act(_ intent: ProjectsIntent) { send(.projects(intent)) }

    public var body: some View {
        GeometryReader { box in
            let width = min(405, max(260, box.size.width * 0.29))
            HStack(alignment: .top, spacing: Metrics.gapPage) {
                library.frame(width: width)
                if let item = view.selected {
                    ScrollView {
                        VStack(spacing: Metrics.gapPage) {
                            summary(item)
                            jobs(item, narrow: box.size.width - width < 700)
                            UsageCard(item.storage)
                        }
                    }.id(item.name)
                } else {
                    Text("No matching projects.").foregroundStyle(Palette.dim)
                        .frame(maxWidth: .infinity, maxHeight: .infinity)
                }
            }
        }
    }

    private var library: some View {
        VStack(spacing: 10) {
            SearchField(text: view.query, hint: "Find projects") { act(.find(text: $0)) }
            HStack {
                Picker("Project status", selection: Binding(get: { view.filter }, set: { act(.filter(filter: $0)) })) {
                    Text("All projects").tag(ProjectFilter.all)
                    Text("Running").tag(ProjectFilter.running)
                    Text("Queued").tag(ProjectFilter.queued)
                    Text("Failed").tag(ProjectFilter.failed)
                    Text("Idle").tag(ProjectFilter.idle)
                }.labelsHidden()
                Button(view.sort) { act(.sort) }.buttonStyle(PlainButton())
            }
            ScrollView {
                LazyVStack(spacing: 4) {
                    ForEach(view.choices, id: \.name) { choice in
                        Button { act(.pick(name: choice.name)) } label: {
                            HStack(spacing: 10) {
                                mark(choice.hue)
                                VStack(alignment: .leading, spacing: 4) {
                                    Text(choice.name).font(.system(size: 14, weight: .semibold))
                                    Text(choice.summary).font(.system(size: 12)).foregroundStyle(Palette.dim)
                                }
                                Spacer(minLength: 2)
                                if choice.issue.isEmpty {
                                    Image(systemName: "chevron.right").foregroundStyle(Palette.dim)
                                } else {
                                    Text(choice.issue).font(.system(size: 12)).foregroundStyle(Palette.bad)
                                        .padding(5).background(Palette.badFill, in: Capsule())
                                }
                            }
                            .lineLimit(1).padding(10).contentShape(Rectangle())
                            .background(choice.name == view.selected?.name ? Palette.hover : Color.clear,
                                        in: .rect(cornerRadius: 10))
                        }.buttonStyle(.plain).help(choice.name)
                    }
                }
            }
        }.padding(12).background(Palette.panel, in: .rect(cornerRadius: Metrics.radius))
    }

    private func mark(_ hue: UInt8) -> some View {
        Image(systemName: "folder").font(.system(size: 19))
            .foregroundStyle(Palette.hue(hue)).frame(width: 39, height: 39)
            .background(Palette.hue(hue).on(Palette.panel, 0.14), in: .rect(cornerRadius: 10))
    }

    private func summary(_ item: ProjectDetail) -> some View {
        VStack(spacing: 16) {
            HStack(spacing: 10) {
                mark(item.hue)
                VStack(alignment: .leading, spacing: 4) {
                    Text(item.name).font(.system(size: 21, weight: .semibold)).textSelection(.enabled)
                    Text(item.about).foregroundStyle(Palette.dim)
                }
                Spacer(minLength: 0)
                Button("View queue ↗") { send(.projectQueue(name: item.name)) }.buttonStyle(PlainButton())
                Button("View files ↗") { send(.projectFiles(name: item.name)) }
                    .buttonStyle(.borderedProminent).tint(Palette.accent).foregroundStyle(Palette.page)
            }
            HStack(spacing: 8) {
                ForEach(item.counts, id: \.label) { c in
                    VStack(alignment: .leading, spacing: 5) {
                        Text(c.label).foregroundStyle(Palette.dim)
                        Text(c.value).font(.system(size: 21, weight: .semibold)).foregroundStyle(ink(c.look))
                    }
                    .frame(maxWidth: .infinity, alignment: .leading).padding(10)
                    .background(Palette.raised, in: .rect(cornerRadius: 10))
                }
            }
        }.padding(16).background(Palette.panel, in: .rect(cornerRadius: Metrics.radius))
    }

    private func ink(_ look: Look) -> Color {
        switch look {
        case .failed: Palette.bad
        case .running: Palette.ok
        case .waiting: Palette.priorityMid
        default: Palette.text
        }
    }

    private func jobs(_ item: ProjectDetail, narrow: Bool) -> some View {
        LazyVStack(spacing: 0) {
            HStack {
                Text("Jobs").font(.system(size: 17, weight: .semibold))
                Spacer()
                Picker("Jobs", selection: Binding(get: { item.mode }, set: { act(.runs(mode: $0)) })) {
                    Text("All").tag(ProjectMode.all)
                    Text("Active").tag(ProjectMode.active)
                    Text("Queued").tag(ProjectMode.queued)
                    Text("Finished").tag(ProjectMode.finished)
                }.labelsHidden().pickerStyle(.segmented).fixedSize()
            }.padding(14)
            if item.runs.isEmpty { Text("No matching jobs.").foregroundStyle(Palette.dim).padding() }
            if !narrow && !item.runs.isEmpty {
                HStack {
                    Text("Job").frame(maxWidth: .infinity, alignment: .leading)
                    Text("Platform").frame(width: 84)
                    Text("CPU").frame(width: 62)
                    Text("Priority").frame(width: 72)
                    Text("Status").frame(width: 110)
                    Text("Elapsed").frame(width: 70)
                    Color.clear.frame(width: 14, height: 1)
                }.foregroundStyle(Palette.dim).padding(.horizontal, 14).frame(height: 34).background(Palette.raised)
            }
            ForEach(item.runs, id: \.id) { job in
                ExperimentHeading(job.group)
                Button { send(.jobs(.inspect(id: job.id))) } label: {
                    run(job, narrow: narrow)
                }.buttonStyle(.plain).help(job.about)
                Divider()
            }
            if !item.more.isEmpty {
                Button(item.more) { send(.queue(.olderRuns)) }.padding()
            }
        }.background(Palette.panel, in: .rect(cornerRadius: Metrics.radius))
    }

    private func run(_ job: ProjectRun, narrow: Bool) -> some View {
        HStack {
            Text(job.badge).foregroundStyle(Palette.hue(job.hue)).padding(6)
                .frame(maxWidth: 110).fixedSize(horizontal: true, vertical: false)
                .background(Palette.hue(job.hue).on(Palette.panel, 0.13), in: .rect(cornerRadius: 6))
            VStack(alignment: .leading, spacing: 4) {
                Text(job.name).fontWeight(.medium)
                if narrow {
                    Text([job.machine, job.cpu, job.priority].joined(separator: " · ")).foregroundStyle(Palette.dim)
                }
            }.frame(maxWidth: .infinity, alignment: .leading)
            if !narrow {
                Text(job.machine).frame(width: 84)
                Text(job.cpu).frame(width: 62)
                HStack(spacing: 4) {
                    PriorityMark(job.priorityHue)
                    Text(job.priority)
                }.frame(width: 72)
            }
            Text(job.status).foregroundStyle(ink(job.look)).frame(width: 110)
            Text(job.elapsed).frame(width: 70)
            Image(systemName: "arrow.up.right").foregroundStyle(Palette.dim).frame(width: 14)
        }
        .lineLimit(1).font(.system(size: 12)).padding(.horizontal, 14).frame(minHeight: 52).contentShape(Rectangle())
    }
}
