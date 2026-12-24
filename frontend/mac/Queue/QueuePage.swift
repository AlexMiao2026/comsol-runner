import Backend
import Shared
import SwiftUI

typealias Act = (QueueIntent) -> Void

/// The chart, the open running job and the two lists share the page's selection.
public struct QueuePage: View {
    let view: QueueView
    let send: (QueueIntent) -> Void
    @State private var hovered: String?
    @State private var moving = false
    @State private var headerHeight: CGFloat = 0

    public init(view: QueueView, act: @escaping (QueueIntent) -> Void) {
        self.view = view
        self.send = act
    }

    private func act(_ intent: QueueIntent) {
        if !moving { send(intent) }
    }

    public var body: some View {
        GeometryReader { area in
            ScrollView {
                let columns = jobColumns(width: area.size.width)
                VStack(alignment: .leading, spacing: 0) {
                    VStack(alignment: .leading, spacing: 0) {
                        summary.padding(.vertical, 6)
                        share.padding(.bottom, 8)
                        ScheduleView(schedule: view.schedule, spans: view.spans, hovered: $hovered,
                                     available: area.size.height * 0.32, act: act)
                    }
                    .padding(.horizontal, 20)
                    if let selected = view.selected {
                        JobRow(row: selected, columns: columns, highlighted: $hovered, act: act)
                    }
                    toolbar(showHint: area.size.width > 1180).padding(.horizontal, 20).padding(.vertical, 7)
                }
                .onGeometryChange(for: CGFloat.self, of: \.size.height) { headerHeight = $0 }
                JobList(view: view, columns: columns, hovered: $hovered, act: act)
                    .frame(height: max(208, area.size.height - headerHeight))
            }
            .scrollBounceBehavior(.basedOnSize)
        }
        .modifier(QueueMove(preview: view.preview, act: send, moving: $moving))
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
                        Text("\(count.jobs)").font(.system(size: 21, weight: .semibold))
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

    /// All jobs in one line, by state.
    private var share: some View {
        let parts = [Look.done, .failed, .stopped, .running, .waiting].map { look in
            (look: look, jobs: view.counts.first { $0.look == look }?.jobs ?? 0)
        }.filter { $0.jobs > 0 }
        let all = parts.reduce(0) { $0 + $1.jobs }
        return GeometryReader { box in
            HStack(spacing: 2) {
                ForEach(parts, id: \.look) { part in
                    RoundedRectangle(cornerRadius: 2).fill(part.look.color)
                        .frame(width: max(0, box.size.width - 2 * CGFloat(parts.count - 1)) * CGFloat(part.jobs) / CGFloat(max(all, 1)))
                }
            }
        }
        .frame(height: 6)
        .accessibilityHidden(true)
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
                Text("Click or scroll on the time axis to zoom.")
                    .font(.small).foregroundStyle(Palette.dim).padding(.horizontal, 8).fixedSize()
            }
            SearchField(text: view.find, hint: "Find a name, file or value") { act(.find(text: $0)) }
        }
    }
}
