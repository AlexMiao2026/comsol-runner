import Backend
import Shared
import SwiftUI

public struct JobsPage: View {
    let view: JobsView
    let send: (Intent) -> Void

    public init(view: JobsView, send: @escaping (Intent) -> Void) {
        self.view = view
        self.send = send
    }

    private func act(_ intent: QueueIntent) { send(.queue(intent)) }
    private func jobs(_ intent: JobsIntent) { send(.jobs(intent)) }

    public var body: some View {
        GeometryReader { box in
            HStack(spacing: Metrics.gapPage) {
                library.frame(width: min(440, max(290, box.size.width * 0.30)))
                    .clipShape(.rect(cornerRadius: Metrics.radius))
                if let row = view.selected {
                    inspector(row, compact: box.size.width < 840).id(row.id)
                    .background(Palette.panel).clipShape(.rect(cornerRadius: Metrics.radius))
                } else {
                    Text("No jobs match this selection.").foregroundStyle(Palette.dim).frame(maxWidth: .infinity)
                }
            }
        }
        .sheet(isPresented: Binding(get: { view.stop != nil }, set: { if !$0 { act(.cancelStop) } })) {
            if let prompt = view.stop { StopSheet(prompt: prompt, act: act) }
        }
    }

    private var library: some View {
        VStack(alignment: .leading, spacing: 8) {
            SearchField(text: view.find, hint: "Find jobs") { jobs(.find(text: $0)) }
            HStack(spacing: 8) {
                Picker("Job status", selection: Binding(get: { view.filter }, set: { jobs(.filter(filter: $0)) })) {
                    Text("All").tag(JobFilter.all)
                    Text("Running").tag(JobFilter.running)
                    Text("Queued").tag(JobFilter.queued)
                    Text("Finished").tag(JobFilter.finished)
                    Text("Failed").tag(JobFilter.failed)
                    Text("Stopped").tag(JobFilter.stopped)
                }
                .labelsHidden()
                Button("Reverse", systemImage: "arrow.up.arrow.down") { jobs(.reverse) }
                    .buttonStyle(PlainButton(picked: view.reversed))
            }
            ScrollViewReader { scroll in
                ScrollView {
                    LazyVStack(spacing: 2) {
                        ForEach(view.rows, id: \.id) { item in
                            VStack(spacing: 0) {
                                ExperimentHeading(item.group)
                                choice(item)
                            }.id(item.id)
                        }
                        if !view.more.isEmpty {
                            Button(view.more) { act(.olderRuns) }.buttonStyle(PlainButton())
                        }
                    }
                }
                .onAppear { if let id = view.selected?.id { scroll.scrollTo(id) } }
                .onChange(of: view.reversed) { if let id = view.selected?.id { scroll.scrollTo(id) } }
            }
        }
        .padding(10)
        .background(Palette.panel)
    }

    private func badge(_ id: String, _ color: Color) -> some View {
        Text(id).font(.system(size: 11, weight: .semibold)).foregroundStyle(color.on(.white, 0.58))
            .lineLimit(2).padding(.horizontal, 4).frame(minWidth: 40, maxWidth: 110, minHeight: 32)
            .fixedSize(horizontal: true, vertical: false)
            .background(color.on(Palette.panel, 0.16), in: .rect(cornerRadius: 5))
    }

    private func choice(_ item: JobChoice) -> some View {
        let hue = Palette.hue(item.hue)
        return Button { jobs(.inspect(id: item.id)) } label: {
            HStack(spacing: 9) {
                badge(item.displayId, hue)
                VStack(spacing: 3) {
                    HStack {
                        Text(item.name).font(.strong)
                        Spacer(minLength: 0)
                        Text(item.status).font(.small).foregroundStyle(ink(item.look))
                    }
                    HStack(spacing: 7) {
                        Text(item.machine)
                        Spacer(minLength: 0)
                        Text(item.cores)
                        PriorityMark(item.priorityHue)
                        Text(item.progress)
                    }
                    .font(.small)
                    .foregroundStyle(Palette.dim)
                }
                .lineLimit(1)
            }
            .padding(.horizontal, 7)
            .padding(.vertical, 9)
            .background(item.picked ? hue.on(Palette.panel, 0.14) : .clear, in: .rect(cornerRadius: 6))
            .overlay(RoundedRectangle(cornerRadius: 6).strokeBorder(item.picked ? hue.on(Palette.panel, 0.48) : .clear))
            .contentShape(.rect)
        }
        .buttonStyle(.plain)
        .contextMenu {
            if let field = item.priority { PriorityActions(field: field, id: item.id, expected: item.expected, act: act) }
        }
        .accessibilityAddTraits(item.picked ? .isSelected : [])
        .help(item.about)
    }

    private func ink(_ look: Look) -> Color {
        switch look {
        case .running: Palette.ok
        case .failed: Palette.bad
        case .paused: Palette.warn
        default: Palette.dim
        }
    }

    private func inspector(_ row: Row, compact: Bool) -> some View {
        let hue = Palette.hue(row.hue)
        return ScrollView {
            VStack(alignment: .leading, spacing: 11) {
                HStack(spacing: 10) {
                    badge(row.displayId, hue).help(row.about)
                    VStack(alignment: .leading, spacing: 3) {
                        HStack {
                            Text(row.name).font(.system(size: 17, weight: .semibold)).lineLimit(2).help(row.name)
                            Text(row.status).font(.small).foregroundStyle(ink(row.look))
                                .fixedSize().padding(.horizontal, 7).padding(.vertical, 2)
                                .background(ink(row.look).on(Palette.page, 0.10), in: .capsule)
                        }
                        Text("\(row.subtitle) · \(row.machine)").font(.small).foregroundStyle(Palette.dim)
                    }
                    Spacer()
                    Button("Timeline ↗") { send(.show(page: .queue)) }.buttonStyle(PlainButton())
                }
                Palette.line.frame(height: 1)
                LazyVGrid(columns: Array(repeating: GridItem(.flexible(), spacing: 0), count: compact ? 3 : 5),
                          alignment: .leading, spacing: 10) {
                    ForEach(Array(view.metrics.enumerated()), id: \.offset) { index, item in
                        metric(item, index: index).help(index == 0 ? row.timeHint : item.context)
                    }
                }
                Palette.line.frame(height: 1)
                if let detail = row.detail {
                    JobDetail(row: row, detail: detail, hue: hue, compact: compact, act: act)
                }
            }
            .padding(14)
            .frame(maxWidth: .infinity, alignment: .leading)
        }
    }

    private func metric(_ item: JobMetric, index: Int) -> some View {
        let symbols = ["clock", "cpu", "memorychip", "waveform.path.ecg", "flag"]
        let inks = [Palette.dim, Palette.accent, Palette.priorityHigh, Palette.ok, Palette.priorityMid]
        return VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: 4) {
                Image(systemName: symbols[index]).foregroundStyle(inks[index])
                Text(item.title)
            }
            .font(.small.weight(.semibold))
            HStack(spacing: 3) {
                if let priority = item.priority { PriorityMark(priority) }
                Text(item.value).font(.system(size: 18, weight: .semibold))
                    .foregroundStyle(item.priority.map { PriorityMark.color($0) } ?? Palette.text)
                    .lineLimit(1).minimumScaleFactor(0.7)
            }
            Text(item.context).font(.system(size: 11)).foregroundStyle(Palette.dim).lineLimit(2)
        }
        .padding(.horizontal, 6)
        .frame(maxWidth: .infinity, alignment: .leading)
        .overlay(alignment: .leading) { if index > 0 { Palette.line.frame(width: 1) } }
    }
}
