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
                    VStack(alignment: .leading, spacing: 0) {
                        summary.padding(.vertical, 6)
                        ScheduleView(schedule: view.schedule, options: options, hovered: $hovered,
                                     size: area.size, inspect: { jobs(.inspect(id: $0)) }, act: act)
                    }
                    .padding(.horizontal, 20)
                    toolbar(showHint: area.size.width > 1290).padding(.horizontal, 20).padding(.vertical, 7)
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

    private var summary: some View {
        HStack(spacing: 2) {
            ForEach(view.counts, id: \.look) { count in
                Button { act(.look(look: count.look)) } label: {
                    HStack(alignment: .firstTextBaseline, spacing: 7) {
                        RoundedRectangle(cornerRadius: 2).fill(count.look.color).frame(width: 9, height: 9)
                        Text("\(count.jobs)").font(.system(size: 15, weight: .semibold))
                            .foregroundStyle(count.look == .failed ? Palette.bad : Palette.text)
                        Text(count.word).foregroundStyle(count.picked ? Palette.text : Palette.dim)
                    }
                    .fixedSize()
                    .padding(.horizontal, 9)
                    .frame(height: 32)
                    .background(count.picked ? Palette.raised : .clear, in: .rect(cornerRadius: 6))
                    .overlay(RoundedRectangle(cornerRadius: 6).strokeBorder(count.picked ? Palette.accent : .clear))
                    .contentShape(.rect)
                }
                .buttonStyle(.plain)
                .help("Show only what is \(count.word)")
                .accessibilityAddTraits(count.picked ? .isSelected : [])
            }
            Spacer()
            Text(view.finish).foregroundStyle(view.paused ? Palette.warn : Palette.dim).multilineTextAlignment(.trailing).padding(.trailing, 10)
            Button(view.paused ? "Resume queue" : "Pause queue") { act(.pause(paused: !view.paused)) }
                .buttonStyle(PlainButton())
                .help(view.paused ? "Let the queue go on" : "Start nothing new. Running jobs go on.")
        }
    }

    @ViewBuilder
    private func toolbar(showHint: Bool) -> some View {
        if let bulk = view.bulk {
            Flow(gap: 8) {
                Text(bulk.text).font(.strong).frame(minHeight: 28)
                ControlStrip(controls: bulk.controls, act: act)
                Button("Untick all") { act(.tickAll(ticked: false)) }.buttonStyle(PlainButton())
            }
        } else {
            tools(showHint: showHint)
        }
    }

    private func tools(showHint: Bool) -> some View {
        HStack(spacing: 4) {
            Text("Job queue").font(.system(size: 15, weight: .semibold)).accessibilityAddTraits(.isHeader)
                .padding(.trailing, 8).fixedSize()
            Button("All jobs ↗") { jobs(.browse(finished: false)) }
                .buttonStyle(PlainButton()).foregroundStyle(Palette.accent)
            ScrollView(.horizontal) {
                HStack(spacing: 4) {
                    ForEach(view.projects, id: \.choice.name) { project in
                        Button { act(.project(name: project.choice.name)) } label: {
                            Text(project.choice.name)
                                .padding(.horizontal, 10)
                                .frame(height: 28)
                                .background(project.choice.picked ? Palette.raised : .clear, in: .rect(cornerRadius: 6))
                                .overlay(RoundedRectangle(cornerRadius: 6).strokeBorder(project.choice.picked ? Palette.accent : .clear))
                                .contentShape(.rect)
                        }
                        .buttonStyle(.plain)
                        .help("Show only \(project.choice.name)")
                        .accessibilityAddTraits(project.choice.picked ? .isSelected : [])
                    }
                }
            }
            .frame(height: 28)
            if showHint {
                Text("Drag the dots to reorder. Right-click a job for options.")
                    .font(.small).foregroundStyle(Palette.dim).padding(.horizontal, 8).fixedSize()
            }
            SearchField(text: view.find, hint: "Find a name, file or value") { act(.find(text: $0)) }
        }
    }
}
