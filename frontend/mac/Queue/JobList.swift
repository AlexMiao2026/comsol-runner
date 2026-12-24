import Backend
import Shared
import SwiftUI

private let headerHeight: CGFloat = 29
private let compactRowHeight: CGFloat = 46

/// Keep the same columns in the waiting and ended tables and in the opened running job.
func jobColumns(width: CGFloat) -> Columns {
    let narrow = width < 1180
    return Columns([
        .fixed(18), .fixed(26), .share(1.1, least: narrow ? 150 : 190),
        .share(1.5, least: narrow ? 120 : 170), .fixed(narrow ? 126 : 142),
        .fixed(narrow ? 98 : 108), .fixed(narrow ? 78 : 92),
        .share(0.9, least: narrow ? 148 : 190), .fixed(30),
    ], in: width - 40, gap: narrow ? 8 : 12)
}

struct JobList: View {
    let view: QueueView
    let columns: Columns
    @Binding var hovered: String?
    let act: Act
    @State private var waitingContent: CGFloat?

    var body: some View {
        GeometryReader { area in
            let limit = min(area.size.height * 0.45, headerHeight + 5 * compactRowHeight)
            let estimate = CGFloat(max(1, view.rows.count)) * compactRowHeight
            let waitingHeight = min(limit, headerHeight + (waitingContent ?? estimate))
            VStack(spacing: 0) {
                table(view.rows, waiting: true).frame(height: waitingHeight)
                table(view.finished, waiting: false)
            }
        }
        .background(Palette.panel)
    }

    private func table(_ rows: [Row], waiting: Bool) -> some View {
        VStack(spacing: 0) {
            head(waiting: waiting)
            ScrollViewReader { scroll in
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 0) {
                        ForEach(rows, id: \.id) { row in
                            JobRow(row: row, columns: columns, highlighted: $hovered, act: act)
                        }
                        if rows.isEmpty {
                            Text(waiting ? view.nothing : "No ended jobs.")
                                .foregroundStyle(Palette.dim).frame(maxWidth: .infinity).padding(14)
                        }
                        if !waiting, !view.timeline.more.isEmpty {
                            Button(view.timeline.more) { act(.olderRuns) }
                                .buttonStyle(PlainButton()).padding(.horizontal, 20).padding(.vertical, 10)
                        }
                    }
                    .onGeometryChange(for: CGFloat.self, of: \.size.height) { height in
                        if waiting { waitingContent = height }
                    }
                }
                .scrollBounceBehavior(.basedOnSize)
                .dragRegion(waiting ? .list : nil)
                .onChange(of: rows.first { $0.detail != nil }?.id) { _, id in
                    if let id { scroll.scrollTo(id, anchor: .top) }
                }
            }
        }
    }

    private func head(waiting: Bool) -> some View {
        HStack(spacing: columns.gap) {
            Group {
                if waiting, let check = view.tickAll {
                    Tick("Tick all waiting jobs shown", checked: check.checked, mixed: check.mixed) {
                        act(.tickAll(ticked: $0))
                    }
                } else { Color.clear }
            }
            .frame(width: columns.widths[0])
            Color.clear.frame(width: columns.widths[1])
            Text(waiting ? view.waitingTitle : view.finishedTitle)
                .font(.system(size: 14, weight: .semibold)).foregroundStyle(Palette.text)
                .frame(width: columns.widths[2], alignment: .leading).accessibilityAddTraits(.isHeader)
            let names = ["Parameters", waiting ? "Target computer" : "Ran on", "Cores, memory", "Priority", waiting ? "Status" : "Result", ""]
            ForEach(Array(names.enumerated()), id: \.offset) { column, name in
                Text(name).frame(width: columns.widths[column + 3], alignment: .leading)
            }
        }
        .font(.small)
        .foregroundStyle(Palette.dim)
        .padding(.horizontal, 20)
        .frame(height: headerHeight)
        .background(Color(hex: 0x171e29))
        .overlay(alignment: .bottom) { Palette.line.frame(height: 1) }
    }
}

struct JobRow: View {
    let row: Row
    let columns: Columns
    @Binding var highlighted: String?
    let act: Act
    @FocusState private var focused: Bool

    private var hue: Color { Palette.hue(row.hue) }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: columns.gap) {
                Group {
                    if let ticked = row.ticked {
                        Tick("Tick \(row.name)", checked: ticked) { act(.tick(id: row.id, ticked: $0)) }
                    } else { Color.clear }
                }
                .frame(width: columns.widths[0], height: 26)
                handle.frame(width: columns.widths[1])
                Button { act(.open(id: row.id)) } label: {
                    name.frame(width: columns.widths[2], alignment: .leading).contentShape(.rect)
                }
                .buttonStyle(.plain)
                .accessibilityValue(row.detail == nil ? "Closed" : "Open")
                params.frame(width: columns.widths[3], alignment: .leading)
                    .contentShape(.rect).onTapGesture { act(.open(id: row.id)) }
                cell(.machine, row.machine, row.gpu ? "GPU" : "").frame(width: columns.widths[4], alignment: .leading)
                cell(.cores, row.cores, row.memory).frame(width: columns.widths[5], alignment: .leading)
                cell(.priority, row.priority, priorityHue: row.priorityHue).frame(width: columns.widths[6], alignment: .leading)
                HStack(spacing: 8) {
                    ProgressCell(progress: row.progress, hue: hue)
                        .contentShape(.rect).onTapGesture { act(.open(id: row.id)) }
                    if !row.resume.isEmpty {
                        Button("Resume") { act(.command(target: row.controls.target, command: .resume)) }
                            .buttonStyle(PlainButton()).font(.small).foregroundStyle(Palette.accent)
                            .help(row.resume).accessibilityLabel("Resume \(row.name)")
                    }
                }
                .frame(width: columns.widths[7], alignment: .leading)
                HStack { Commands(controls: row.controls, act: act, compact: true) }
                    .frame(width: columns.widths[8], alignment: .trailing)
            }
            .padding(.vertical, 4)
            .padding(.horizontal, 20)
            .frame(minHeight: compactRowHeight)
            .background(highlighted == row.id || row.ticked == true ? Palette.raised : .clear)
            .contentShape(.rect)
            .onHover { inside in
                if inside { highlighted = row.id }
                else if highlighted == row.id { highlighted = nil }
            }
            .accessibilityElement(children: .contain)
            if let detail = row.detail {
                JobDetail(job: row.id, archive: row.archive, detail: detail, hue: hue, act: act)
            }
        }
        .dragRegion(row.movable ? .row(row.id) : nil)
        .background(row.detail == nil ? .clear : Color(hex: 0x141a23))
        .overlay(alignment: .leading) { row.detail == nil ? nil : hue.frame(width: 3) }
        .overlay(alignment: .bottom) { Palette.line.frame(height: 1) }
    }

    @ViewBuilder private var handle: some View {
        if row.movable {
            sign
                .dragRegion(.handle(row.id))
                .focusable()
                .focused($focused)
                .onTapGesture { focused = true }
                .onKeyPress(keys: [.upArrow, .downArrow]) { key in
                    act(.step(id: row.id, down: key.key == .downArrow))
                    return .handled
                }
                .help("Drag, or use the up and down arrows to move this job.")
                .accessibilityLabel("Move \(row.name)")
                .accessibilityAdjustableAction { direction in
                    act(.step(id: row.id, down: direction == .increment))
                }
        } else { sign }
    }

    private var sign: some View {
        Group {
            if let place = row.place, row.look == .waiting {
                Text("\(place)").font(.strong)
            } else {
                Image(systemName: row.look.symbol).font(.system(size: 12, weight: .semibold))
            }
        }
        .foregroundStyle(row.look == .running ? .white : row.look == .waiting ? Palette.text : row.look == .done ? Palette.ok : row.look == .failed ? Palette.bad : row.look == .paused ? Palette.warn : Palette.dim)
        .frame(width: 26, height: 26)
        .background(row.look == .running ? hue.on(.black, 0.62) : row.look == .waiting ? Color(hex: 0x232c39) : row.look == .failed ? Palette.badFill : .clear, in: .rect(cornerRadius: 6))
    }

    private var name: some View {
        HStack(spacing: 8) {
            Image(systemName: "chevron.right").font(.system(size: 11, weight: .semibold)).foregroundStyle(Palette.dim)
                .rotationEffect(.degrees(row.detail == nil ? 0 : 90)).frame(width: 12)
            VStack(alignment: .leading, spacing: 1) {
                HStack(spacing: 7) {
                    RoundedRectangle(cornerRadius: 2.5).fill(hue).frame(width: 9, height: 9)
                    Text(row.name).font(.system(size: 14, weight: .semibold)).lineLimit(2)
                }
                Text(row.about).font(.small).foregroundStyle(Palette.dim)
            }
        }
    }

    private var params: some View {
        Flow {
            if !row.file.isEmpty { Text(row.file).font(.code).foregroundStyle(Palette.dim).padding(.vertical, 1) }
            ForEach(row.params, id: \.self) { param in
                (Text(param.name.isEmpty ? "" : "\(param.name) ").foregroundStyle(param.varies ? hue.on(.white, 0.25) : Palette.dim) + Text(param.value))
                    .padding(.horizontal, 7)
                    .padding(.vertical, 1)
                    .background(param.varies ? hue.on(Palette.panel, 0.24) : Color(hex: 0x1c232e), in: .rect(cornerRadius: 4))
            }
        }
    }

    private func cell(_ kind: QueueFieldKind, _ first: String, _ second: String = "", priorityHue: UInt8? = nil) -> some View {
        VStack(alignment: .leading, spacing: 1) {
            if let field = row.controls.fields.first(where: { $0.kind == kind }) {
                FieldMenu(field: field, target: row.controls.target, act: act)
            } else {
                Text(first)
                    .padding(.vertical, priorityHue == nil ? 0 : 4)
                    .priorityTint(priorityHue)
                    .onTapGesture { act(.open(id: row.id)) }
            }
            if !second.isEmpty { Text(second).font(.small).foregroundStyle(Palette.dim) }
        }
    }
}

private struct ProgressCell: View {
    let progress: JobProgress
    let hue: Color

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            if progress.parts.count > 1 {
                strip.frame(height: 10)
            } else if !progress.percent.isEmpty, let part = progress.parts.first {
                GeometryReader { box in
                    Color(hex: 0x2a3341)
                    hue.frame(width: box.size.width * CGFloat(part.percent) / 100).clipShape(.rect(cornerRadius: 3))
                }
                .frame(height: 6)
                .clipShape(.rect(cornerRadius: 3))
            }
            (Text(progress.percent.isEmpty ? "" : "\(progress.percent) ").fontWeight(.semibold) + Text(progress.text)
                + Text(progress.more.isEmpty ? "" : ", \(progress.more)").font(.small).foregroundStyle(Palette.dim))
            if let remark = progress.remark { Text(remark.text).foregroundStyle(remark.tone.color) }
        }
    }

    /// A part for every run.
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
        case .done: hue
        case .running: Color(hex: 0x465369)
        case .failed, .stopped, .paused: look.color
        case .waiting: Color(hex: 0x2a3341)
        }
    }
}
