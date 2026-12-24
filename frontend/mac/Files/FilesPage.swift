import Backend
import Shared
import SwiftUI

/// The page Files: a row for each folder with the size of every kind of file.
public struct FilesPage: View {
    let view: FilesView
    let act: (FilesIntent) -> Void
    @State private var width: CGFloat = 0

    public init(view: FilesView, act: @escaping (FilesIntent) -> Void) {
        self.view = view
        self.act = act
    }

    private var columns: Columns {
        Columns([.share(1.7, least: 230)] + view.columns.dropLast().map { _ in .share(1, least: 102) } + [.fixed(78)], in: width - 40, gap: width < 1100 ? 8 : 12)
    }

    public var body: some View {
        VStack(spacing: 12) {
            summary
            shares.frame(height: 30)
        }
        .padding(.horizontal, 20)
        .padding(.vertical, 12)
        ScrollViewReader { scroll in
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 0, pinnedViews: .sectionHeaders) {
                    Section {
                        ForEach(view.rows, id: \.id) { row in FolderLine(row: row, columns: columns, act: act) }
                        if !view.unfinishedHead.isEmpty {
                            Text(view.unfinishedHead).foregroundStyle(Palette.dim).padding(.horizontal, 20).padding(.top, 16).padding(.bottom, 6)
                        }
                        ForEach(view.unfinished, id: \.id) { row in FolderLine(row: row, columns: columns, act: act) }
                        if !view.nothing.isEmpty {
                            Text(view.nothing).foregroundStyle(Palette.dim).frame(maxWidth: .infinity).padding(40)
                        }
                    } header: { head }
                }
            }
            .onChange(of: openFolder, initial: true) {
                if let openFolder { scroll.scrollTo(openFolder, anchor: .center) }
            }
        }
        .background(Palette.panel)
        .overlay(alignment: .top) { Palette.line.frame(height: 1) }
        .onGeometryChange(for: CGFloat.self, of: \.size.width) { width = $0 }
        CleaningBar(cleaning: view.cleaning, act: act)
    }

    private var openFolder: String? {
        view.rows.first { $0.inside != nil }?.id ?? view.unfinished.first { $0.inside != nil }?.id
    }

    private var summary: some View {
        HStack(alignment: .firstTextBaseline, spacing: 14) {
            Text(view.total).font(.system(size: 21, weight: .semibold)) + Text(" in \(view.folders)").font(.system(size: 16)).foregroundStyle(Palette.dim)
            Text(view.free).foregroundStyle(Palette.dim)
            Spacer()
            SearchField(text: view.find, hint: "Find a folder") { act(.find(text: $0)) }
            Picker("Project", selection: Binding(
                get: { view.projects.firstIndex { $0.picked } ?? 0 },
                set: { act(.project(name: $0 == 0 ? nil : view.projects[$0].name)) }
            )) {
                ForEach(Array(view.projects.enumerated()), id: \.offset) { place, choice in Text(choice.name).tag(place) }
            }
            .labelsHidden()
            .controlSize(.large)
            .fixedSize()
        }
    }

    /// All files by kind.
    private var shares: some View {
        GeometryReader { box in
            HStack(spacing: 2) {
                ForEach(Array(view.columns.dropLast().enumerated()), id: \.offset) { place, kind in
                    let width = max(3, (box.size.width - 8) * kind.share)
                    Palette.hue(place).on(.black, 0.68).frame(width: width)
                        .overlay(alignment: .trailing) {
                            Palette.badFill.frame(width: width * kind.marked)
                        }
                        .overlay(alignment: .leading) {
                            if width > kind.shareRoom { Text(kind.shareText).font(.strong).foregroundStyle(.white).padding(.leading, 10) }
                        }
                        .help("\(kind.name): \(kind.size)")
                }
            }
            .clipShape(.rect(cornerRadius: 6))
        }
        .accessibilityHidden(true)
    }

    private var head: some View {
        HStack(spacing: columns.gap) {
            HStack(spacing: 12) {
                let cleaning = view.cleaning
                Tick("Tick all finished folders shown", checked: cleaning.allTicked, mixed: cleaning.partlyTicked) {
                    act(.tickAll(picked: $0))
                }
                .disabled(!cleaning.canTickAll)
                .frame(width: 18)
                Button { act(.sort(order: .newest)) } label: {
                    Text(view.head).font(.strong).underline(view.newestFirst, color: Palette.accent)
                }
                .buttonStyle(.plain)
            }
            .frame(width: columns.widths[0], alignment: .leading)
            ForEach(Array(view.columns.enumerated()), id: \.offset) { place, column in
                Button { act(.sort(order: column.order)) } label: {
                    HStack(spacing: 7) {
                        if column.order != .all { RoundedRectangle(cornerRadius: 3).fill(Palette.hue(place)).frame(width: 11, height: 11) }
                        VStack(alignment: column.order == .all ? .trailing : .leading, spacing: 1) {
                            Text(column.name).font(.strong).underline(column.sorted, color: Palette.accent)
                            Text(column.size).font(.small).foregroundStyle(Palette.dim)
                        }
                    }
                    .contentShape(.rect)
                }
                .buttonStyle(.plain)
                .help("\(column.about.isEmpty ? "" : "\(column.name): \(column.about). ")Click to put the largest first.")
                .accessibilityAddTraits(column.sorted ? .isSelected : [])
                .frame(width: columns.widths[place + 1], alignment: column.order == .all ? .trailing : .leading)
            }
        }
        .padding(.horizontal, 20)
        .frame(minHeight: 48)
        .background(Palette.panel)
        .overlay(alignment: .bottom) { Palette.line.frame(height: 1) }
    }
}

private struct FolderLine: View {
    let row: FolderRow
    let columns: Columns
    let act: (FilesIntent) -> Void
    @State private var hovered = false

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: columns.gap) {
                HStack(spacing: 12) {
                    Group {
                        if row.selectable {
                            Tick("Tick \(row.name)", checked: row.ticked) { act(.tick(folder: row.id, picked: $0)) }
                        } else {
                            Image(systemName: "lock").foregroundStyle(Palette.dim).accessibilityLabel("Not finished")
                        }
                    }
                    .frame(width: 18)
                    Button { act(.open(folder: row.id)) } label: {
                        HStack(spacing: 8) {
                            Image(systemName: row.inside == nil ? "folder" : "folder.fill").foregroundStyle(Palette.dim).frame(width: 20)
                            VStack(alignment: .leading, spacing: 1) {
                                Text(row.name).font(.system(size: 14, weight: .semibold))
                                Text(row.about).font(.small).foregroundStyle(Palette.dim)
                            }
                        }
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .contentShape(.rect)
                    }
                    .buttonStyle(.plain)
                }
                .frame(width: columns.widths[0], alignment: .leading)
                ForEach(Array(row.sizes.enumerated()), id: \.offset) { place, size in
                    meter(size, hue: Palette.hue(place)).frame(width: columns.widths[place + 1], alignment: .leading)
                        .contentShape(.rect)
                        .onTapGesture { act(.open(folder: row.id)) }
                }
                Text(row.all).font(.strong).frame(width: columns.widths[row.sizes.count + 1], alignment: .trailing)
                    .onTapGesture { act(.open(folder: row.id)) }
            }
            .padding(.vertical, 7)
            .padding(.horizontal, 20)
            .frame(minHeight: 52)
            .background(hovered ? Color(hex: 0x171d27) : .clear)
            .contentShape(.rect)
            .onHover { hovered = $0 }
            .accessibilityElement(children: .contain)
            if let inside = row.inside { contents(inside) }
        }
        .background(row.ticked ? Palette.raised : row.inside == nil ? .clear : Color(hex: 0x141a23))
        .overlay(alignment: .bottom) { Palette.line.frame(height: 1) }
    }

    private func meter(_ size: Size, hue: Color) -> some View {
        VStack(alignment: .leading, spacing: 3) {
            Text(size.text.isEmpty ? "–" : size.text)
                .foregroundStyle(size.marked ? Palette.bad : size.text.isEmpty ? Palette.dim : Palette.text)
                .strikethrough(size.marked)
            GeometryReader { box in
                if !size.text.isEmpty {
                    Color(hex: 0x1e2632)
                    (size.marked ? Palette.bad : hue).frame(width: max(2, box.size.width * size.part)).clipShape(.rect(cornerRadius: 3))
                }
            }
            .frame(height: 5)
            .clipShape(.rect(cornerRadius: 3))
        }
    }

    /// The files stand in the column of their kind.
    private func contents(_ inside: Contents) -> some View {
        HStack(alignment: .top, spacing: columns.gap) {
            VStack(alignment: .leading, spacing: 8) {
                if !inside.message.isEmpty { Text(inside.message).foregroundStyle(Palette.dim) }
                Text(inside.path).font(.code).foregroundStyle(Palette.dim).textSelection(.enabled)
                Button("Open folder") { act(.reveal(folder: row.id)) }.buttonStyle(PlainButton())
            }
            .padding(.leading, 30)
            .frame(width: columns.widths[0], alignment: .leading)
            ForEach(Array(inside.kinds.enumerated()), id: \.offset) { place, kind in
                VStack(alignment: .leading, spacing: 4) {
                    ForEach(kind.files, id: \.name) { file in
                        VStack(alignment: .leading, spacing: 0) {
                            Text(file.name) + Text(file.times.isEmpty ? "" : " \(file.times)").foregroundStyle(Palette.dim)
                            Text(file.size).foregroundStyle(Palette.dim)
                        }
                    }
                }
                .font(.small)
                .foregroundStyle(kind.marked ? Palette.bad : Palette.text)
                .strikethrough(kind.marked)
                .frame(width: columns.widths[place + 1], alignment: .leading)
            }
        }
        .padding(.horizontal, 20)
        .padding(.bottom, 14)
    }
}
