import Backend
import Shared
import SwiftUI

struct JobColumns: Equatable {
    let gap: CGFloat
    let widths: [CGFloat]
    let action: CGFloat = 56
    let compact: Bool

    init(width: CGFloat) {
        compact = width < 1200
        gap = compact ? 2 : 6
        let cells: [Columns.Width] = [
            .fixed(22), .fixed(16), .fixed(compact ? 84 : 105),
            .share(1, least: 60), .share(1.4, least: 68), .fixed(compact ? 54 : 60),
            .fixed(compact ? 72 : 98), .fixed(compact ? 43 : 59), .fixed(compact ? 49 : 72),
            .fixed(compact ? 35 : 49), .fixed(compact ? 76 : 92), .fixed(compact ? 101 : 130),
            .fixed(compact ? 55 : 66), .fixed(compact ? 55 : 66), .fixed(compact ? 48 : 55), .fixed(action),
        ]
        widths = Columns(cells, in: width - 32, gap: gap).widths
    }
}

private extension Row {
    var previewTarget: String { detail?.controls.target ?? id }
}

struct JobList: View, Equatable {
    // Reused rows retain their array buffers. A new clock or RAM sample only affects the timeline.
    nonisolated static func == (lhs: Self, rhs: Self) -> Bool {
        let a = lhs.view, b = rhs.view
        return lhs.columns == rhs.columns && a.active == b.active && a.rows == b.rows &&
            a.finished == b.finished && a.choices == b.choices && a.tickAll == b.tickAll &&
            a.runningCollapsed == b.runningCollapsed && a.queuedCollapsed == b.queuedCollapsed &&
            a.runningTitle == b.runningTitle && a.waitingTitle == b.waitingTitle &&
            a.previewRevision == b.previewRevision && a.find == b.find &&
            a.projects == b.projects && a.counts == b.counts &&
            a.nothing == b.nothing && a.collapsed == b.collapsed &&
            a.finishedTitle == b.finishedTitle && a.timeline.more == b.timeline.more
    }

    let view: QueueView
    let columns: JobColumns
    @Binding var hovered: String?
    @Binding var position: ScrollPosition
    let jobs: (JobsIntent) -> Void
    let act: Act

    private var previewRow: String? {
        for section in [view.runningCollapsed ? [] : view.active, view.queuedCollapsed ? [] : view.rows,
                        view.collapsed ? [] : view.finished] {
            if let row = section.first(where: { !$0.preview.isEmpty }) { return row.id }
        }
        return nil
    }

    private func heading(_ title: String, _ collapsed: Bool, _ toggle: QueueIntent) -> some View {
        Button { act(toggle) } label: {
            Label(title, systemImage: collapsed ? "chevron.right" : "chevron.down")
                .font(.strong)
                .padding(.horizontal, 20)
                .frame(maxWidth: .infinity, minHeight: 32, alignment: .leading)
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .background(Palette.raised)
        .accessibilityValue(collapsed ? "Collapsed" : "Expanded")
    }

    var body: some View {
        VStack(spacing: 0) {
            head
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 0) {
                    heading(view.runningTitle, view.runningCollapsed, .toggleRunning)
                    if !view.runningCollapsed { rows(view.active) }
                    heading(view.waitingTitle, view.queuedCollapsed, .toggleQueued)
                    if !view.queuedCollapsed {
                        rows(view.rows)
                        if !view.nothing.isEmpty { Text(view.nothing).foregroundStyle(Palette.dim).padding(14) }
                    }
                    heading(view.finishedTitle, view.collapsed, .toggleFinished)
                    if !view.collapsed {
                        rows(view.finished)
                        if view.finished.isEmpty { Text("No finished jobs.").foregroundStyle(Palette.dim).padding(14) }
                        if !view.timeline.more.isEmpty {
                            Button(view.timeline.more) { act(.olderRuns) }
                                .buttonStyle(PlainButton()).padding(.horizontal, 20).padding(.vertical, 10)
                        }
                    }
                }
                .scrollTargetLayout()
                .dragRegion(.content)
            }
            .scrollPosition($position)
            .onChange(of: view.previewRevision) {
                if let previewRow { position.scrollTo(id: previewRow) }
            }
            .onChange(of: view.find) { position.scrollTo(edge: .top) }
            .onChange(of: view.projects.first { $0.choice.picked }?.choice.name) { position.scrollTo(edge: .top) }
            .onChange(of: view.counts.first(where: \.picked)?.look) { position.scrollTo(edge: .top) }
            .scrollBounceBehavior(.basedOnSize)
            .dragRegion(.list)
        }
        .background(Palette.panel)
    }

    private func resolved(_ entry: Row) -> Row {
        guard let group = entry.controls.group else { return entry }
        var row = entry
        row.controls.fields = view.choices[Int(group)]
        return row
    }

    private func rows(_ entries: [Row]) -> some View {
        ForEach(entries, id: \.id) { row in
            JobRow(row: resolved(row), columns: columns, highlighted: $hovered,
                   inspect: { jobs(.inspect(id: row.previewTarget)) }, act: act)
        }
    }

    private var head: some View {
        HStack(spacing: columns.gap) {
            Color.clear.frame(width: columns.widths[0])
            Group {
                if let check = view.tickAll {
                    Tick("Tick all shown queued jobs", checked: check.checked, mixed: check.mixed) {
                        act(.tickAll(ticked: $0))
                    }
                } else { Color.clear }
            }
            .frame(width: columns.widths[1])
            let names = ["ID", "Job", "Project", "Runtime", "Platform", "CPU", "RAM", "GPU", "Priority", "Status",
                         "Start time", "End time", "Elapsed"]
            ForEach(Array(names.enumerated()), id: \.offset) { column, name in
                Text(name).frame(width: columns.widths[column + 2], alignment: .leading).lineLimit(1)
            }
            Color.clear.frame(width: columns.action)
        }
        .font(.system(size: columns.compact ? 11 : 12))
        .foregroundStyle(Palette.dim)
        .padding(.horizontal, 16)
        .frame(height: 29)
        .background(Palette.raised)
        .overlay(alignment: .bottom) { Palette.line.frame(height: 1) }
    }
}

struct JobRow: View {
    let row: Row
    let columns: JobColumns
    @Binding var highlighted: String?
    let inspect: () -> Void
    let act: Act

    private var hue: Color { Palette.hue(row.hue) }
    private var priority: QueueField? { row.controls.fields.first { $0.kind == .priority } }
    private var expanded: Bool { !row.preview.isEmpty }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            cells
                .font(.system(size: columns.compact ? 11 : 12).monospacedDigit())
                .padding(.vertical, 4)
                .padding(.horizontal, 16)
                .frame(minHeight: 36)
                .overlay(alignment: .top) { row.boundary ? Palette.edge.frame(height: 1) : nil }
            if expanded { preview }
        }
        .background {
            // Only empty space falls through here. Buttons and menus own their clicks.
            background.contentShape(.rect).onTapGesture(perform: open)
        }
        .contentShape(.rect)
        .onHover { inside in
            if inside { highlighted = row.id }
            else if highlighted == row.id { highlighted = nil }
        }
        .accessibilityElement(children: .contain)
        .contextMenu {
            JobMenu(title: row.displayId, controls: row.controls, inspect: inspect, act: act)
        }
        .dragRegion(row.movable ? .row(row.id) : nil)
        .overlay(alignment: .leading) { expanded ? hue.frame(width: 3) : nil }
        .overlay(alignment: .bottom) { Palette.line.frame(height: 1) }
    }

    private var background: Color {
        if expanded { return Palette.raised }
        if row.ticked == true { return Color(hex: 0x14283c) }
        return highlighted == row.id ? Palette.raised : .clear
    }

    private var preview: some View {
        LazyVGrid(columns: [GridItem(.adaptive(minimum: 180), spacing: 10, alignment: .leading)], alignment: .leading, spacing: 4) {
            ForEach(row.preview, id: \.name) { fact in
                HStack(spacing: 5) {
                    Text(fact.name).foregroundStyle(Palette.dim).fixedSize()
                    Text(fact.value).foregroundStyle(Palette.text)
                }
                .help("\(fact.name) · \(fact.value)")
                .accessibilityElement(children: .combine)
            }
        }
        .font(.small.monospacedDigit())
        .lineLimit(1)
        .padding(.leading, columns.compact ? 20 : 76)
        .padding(.trailing, 20)
        .frame(maxWidth: .infinity, minHeight: 18, alignment: .leading)
        .padding(.bottom, 7)
        .contentShape(.rect).onTapGesture(perform: open)
    }

    private var cells: some View {
        HStack(spacing: columns.gap) {
            Group {
                if row.movable, let priority {
                    JobGrip(row: row, field: priority, act: act)
                } else { Color.clear }
            }
            .frame(width: columns.widths[0], height: 28)
            Group {
                if let ticked = row.ticked {
                    Tick("Tick \(row.name)", checked: ticked) { act(.tick(id: row.id, ticked: $0)) }
                } else { Color.clear }
            }
            .frame(width: columns.widths[1], height: 26)
            Text(row.displayId)
                .font(.system(size: columns.compact ? 11 : 12, weight: .semibold, design: .monospaced))
                .lineLimit(1)
                .foregroundStyle(hue.on(.white, 0.55))
                .frame(width: columns.widths[2], alignment: .leading)
                .help(row.about)
                .contentShape(.rect).onTapGesture { open() }
            Button(action: open) {
                name.frame(width: columns.widths[3], alignment: .leading).contentShape(.rect)
            }
            .buttonStyle(.plain)
            .help(row.about)
            .accessibilityHint(expanded ? "Hide preview" : "Show preview")
            .accessibilityAddTraits(expanded ? .isSelected : [])
            Text(row.project).lineLimit(1).help(row.project)
                .frame(width: columns.widths[4], alignment: .leading)
                .contentShape(.rect).onTapGesture(perform: open)
            Text(row.runtime).lineLimit(1)
                .frame(width: columns.widths[5], alignment: .leading)
                .contentShape(.rect).onTapGesture(perform: open)
            HStack(spacing: 4) {
                Image(systemName: row.system?.symbol ?? "display.2")
                    .foregroundStyle(Palette.dim).accessibilityHidden(true)
                cell(.machine, row.machine)
            }
            .frame(width: columns.widths[6], alignment: .leading)
            cell(.cores, row.cores).frame(width: columns.widths[7], alignment: .leading)
            cell(.memory, row.memory).frame(width: columns.widths[8], alignment: .leading)
            cell(.gpu, row.gpuText).frame(width: columns.widths[9], alignment: .leading)
            cell(.priority, row.priority, priorityHue: row.priorityHue)
                .frame(width: columns.widths[10], alignment: .leading)
            status.padding(.trailing, 6).frame(width: columns.widths[11], alignment: .leading)
            ForEach(Array([row.started, row.ended, row.elapsed].enumerated()), id: \.offset) { index, value in
                Text(value).lineLimit(1).help(row.timeHint).foregroundStyle(Palette.dim)
                    .frame(width: columns.widths[12 + index], alignment: .leading)
                    .contentShape(.rect).onTapGesture(perform: open)
            }
            HStack(spacing: 0) {
                Commands(controls: row.controls, act: act, compact: true)
                Button(action: inspect) {
                    Image(systemName: "arrow.up.right").frame(width: 28, height: 28).contentShape(.rect)
                }
                .buttonStyle(.plain)
                .foregroundStyle(Palette.accent)
                .help("Open in Jobs").accessibilityLabel("Open \(row.name) in Jobs")
            }
            .frame(width: columns.action, alignment: .trailing)
        }
    }

    private func open() { act(.open(id: row.previewTarget)) }

    private var name: some View {
        HStack(spacing: 7) {
            Text(row.name).font(.strong).lineLimit(1)
            if !columns.compact {
                Image(systemName: expanded ? "chevron.down" : "chevron.right")
                    .font(.system(size: 11)).foregroundStyle(Palette.dim)
                    .frame(width: 12).accessibilityHidden(true)
            }
        }
    }

    @ViewBuilder
    private func cell(_ kind: QueueFieldKind, _ text: String, priorityHue: UInt8? = nil) -> some View {
        if let field = row.controls.fields.first(where: { $0.kind == kind }) {
            FieldMenu(field: field, expected: row.controls.expected, act: act)
        } else {
            HStack(spacing: 4) {
                if let priorityHue { PriorityMark(priorityHue) }
                Text(text).lineLimit(1).help(text)
            }
                .padding(.vertical, priorityHue == nil ? 0 : 4)
                .priorityTint(priorityHue)
                .onTapGesture { open() }
        }
    }

    private var status: some View {
        HStack(spacing: 3) {
            ProgressCell(row: row)
                .help([row.progress.text, row.progress.more, row.nextHint].filter { !$0.isEmpty }.joined(separator: "\n"))
                .contentShape(.rect).onTapGesture { open() }
            if !row.resume.isEmpty {
                Button("Resume", systemImage: "play.circle.fill") {
                    act(.command(target: row.controls.target, command: .resume))
                }
                .labelStyle(.iconOnly).buttonStyle(.plain).foregroundStyle(Palette.accent)
                .help(row.resume).accessibilityLabel("Resume \(row.name)")
            }
        }
    }
}

private struct ProgressCell: View {
    let row: Row
    private var progress: JobProgress { row.progress }
    private var hue: Color { row.lastSeen ? Palette.dim : row.look.queueColor }

    var body: some View {
        VStack(alignment: .leading, spacing: 3) {
            HStack(spacing: 4) {
                Image(systemName: row.lastSeen ? "clock" : row.look.queueSymbol).accessibilityHidden(true)
                Text(row.status).fontWeight(.medium).lineLimit(1)
                Spacer(minLength: 0)
                if let place = row.place { Text("#\(place)").foregroundStyle(Palette.dim) }
                if !progress.percent.isEmpty { Text(progress.percent).bold() }
            }
            .foregroundStyle(hue)
            if progress.parts.count > 1 {
                strip.frame(height: 5)
            } else if !progress.percent.isEmpty, let part = progress.parts.first {
                GeometryReader { box in
                    Palette.hover
                    hue.frame(width: box.size.width * CGFloat(part.percent) / 100).clipShape(.capsule)
                }
                .frame(height: 3)
                .clipShape(.capsule)
            }
            if let remark = progress.remark { Text(remark.text).foregroundStyle(remark.tone.color) }
        }
    }

    private var strip: some View {
        let runs = progress.parts.reduce(0) { $0 + $1.runs }
        return Canvas { context, size in
            let width = (size.width - 2 * CGFloat(progress.parts.count - 1)) / CGFloat(max(1, runs))
            var x: CGFloat = 0
            for part in progress.parts {
                let box = CGRect(x: x, y: 0, width: width * CGFloat(part.runs), height: size.height)
                context.fill(Path(roundedRect: box, cornerRadius: 2), with: .color(color(part.look)))
                if part.look == .running {
                    let gone = CGRect(origin: box.origin, size: CGSize(width: box.width * CGFloat(part.percent) / 100, height: box.height))
                    context.fill(Path(roundedRect: gone, cornerRadius: 2), with: .color(hue.on(.white, 0.45)))
                }
                x = box.maxX + 2
            }
        }
    }

    private func color(_ look: Look) -> Color {
        switch look {
        case .done: Palette.ok
        case .running: Color(hex: 0x465369)
        case .failed, .stopped, .paused: look.color
        case .waiting: Color(hex: 0x2a3341)
        }
    }
}
