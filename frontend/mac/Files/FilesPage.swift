import Backend
import Shared
import SwiftUI

public struct FilesPage: View {
    let view: FilesView
    let act: (FilesIntent) -> Void

    public init(view: FilesView, act: @escaping (FilesIntent) -> Void) {
        self.view = view
        self.act = act
    }

    public var body: some View {
        VStack(spacing: 0) {
            UsageCard(view.storage)
            CleaningBar(view: view, act: act)
            if let list = view.list {
                FileTable(data: list, cleaning: view.cleaning, act: act)
            } else {
                tree
            }
        }
        .sheet(isPresented: Binding(
            get: { view.cleaning.preview != nil },
            set: { if !$0 { act(.cancel) } }
        )) {
            if let preview = view.cleaning.preview {
                RemovalSheet(preview: preview, act: act).id(preview.confirmation)
            }
        }
    }

    private var tree: some View {
        ScrollViewReader { scroll in
            ScrollView {
                LazyVStack(spacing: 0, pinnedViews: .sectionHeaders) {
                    Section {
                        folders(view.rows)
                        if !view.unfinishedHead.isEmpty {
                            Text(view.unfinishedHead).font(.small).foregroundStyle(Palette.dim)
                                .frame(maxWidth: .infinity, alignment: .leading).padding(.horizontal, 18).padding(.vertical, 8)
                        }
                        folders(view.unfinished)
                        if !view.nothing.isEmpty { Text(view.nothing).foregroundStyle(Palette.dim).padding(40) }
                    } header: { header }
                }
            }
            .onChange(of: expanded, initial: true) { old, new in
                if let id = new.first(where: { !old.contains($0) }) ?? (old == new ? new.first : nil) {
                    scroll.scrollTo(id, anchor: .center)
                }
            }
        }
    }

    private var expanded: [String] {
        (view.rows + view.unfinished).compactMap { $0.inside == nil ? nil : $0.id }
    }

    private var header: some View {
        HStack(spacing: 10) {
            Tick("Select all listed finished files", checked: view.cleaning.allTicked, mixed: view.cleaning.partlyTicked) {
                act(.tickAll(picked: $0))
            }
            .disabled(!view.cleaning.canTickAll)
            .frame(width: 18)
            sort("Name", .name)
            Text(view.folders)
            Spacer()
            sort("Size", .all).frame(width: 92, alignment: .trailing)
            Text("Show in folder").frame(width: 106)
        }
        .font(.small).foregroundStyle(Palette.dim)
        .padding(.horizontal, 16).frame(height: 34).background(Palette.panel)
        .overlay(alignment: .bottom) { Palette.line.frame(height: 1) }
    }

    private func sort(_ title: String, _ order: Backend.Order) -> some View {
        Button { act(.sort(order: order)) } label: {
            HStack(spacing: 4) {
                Text(title).font(.strong)
                Image(systemName: view.sort != order ? "arrow.up.arrow.down" : view.descending ? "arrow.down" : "arrow.up")
            }
        }
        .buttonStyle(.plain)
    }

    private func folders(_ rows: [FolderRow]) -> some View {
        ForEach(rows, id: \.id) { row in
            TreeLine(key: row.id, title: row.name, path: row.path, count: row.count, size: row.all,
                     depth: 0, hue: row.hue, directory: true, expanded: row.inside != nil,
                     ticked: row.ticked, mixed: row.mixed, selectable: row.selectable, act: act)
                .id(row.id)
                .help(row.about + "\n" + row.path)
            if let inside = row.inside {
                if !inside.message.isEmpty { Text(inside.message).foregroundStyle(Palette.dim).padding(8) }
                ForEach(inside.kinds.flatMap(\.files), id: \.key) { file in
                    TreeLine(key: file.key, title: file.label, path: file.path, count: file.count, size: file.size,
                             depth: file.depth, hue: file.hue, directory: file.directory, expanded: file.expanded,
                             ticked: file.ticked, mixed: file.mixed, selectable: true, act: act)
                }
            }
        }
    }
}

private struct TreeLine: View {
    let key, title, path, count, size: String
    let depth, hue: UInt32
    let directory, expanded, ticked, mixed, selectable: Bool
    let act: (FilesIntent) -> Void
    @State private var hovered = false

    private var tint: Color { Palette.hue(hue).on(Palette.text, 0.68) }
    private var background: Color {
        if hovered { return Palette.raised }
        if ticked { return Palette.accent.on(Palette.page, 0.07) }
        return depth == 0 && expanded ? Palette.panel : Palette.page
    }

    var body: some View {
        HStack(spacing: 10) {
            Tick("Select \(key)", checked: ticked, mixed: mixed) { act(.tick(folder: key, picked: $0)) }
                .disabled(!selectable)
                .frame(width: 18)
            Button {
                act(directory ? .open(folder: key) : .tick(folder: key, picked: !ticked))
            } label: {
                HStack(spacing: 9) {
                    if depth > 0 {
                        Palette.edge.frame(width: 1).overlay(alignment: .leading) { Palette.edge.frame(width: 10, height: 1) }
                    }
                    if directory {
                        Image(systemName: expanded ? "chevron.down" : "chevron.right").frame(width: 12).foregroundStyle(Palette.dim)
                    }
                    Image(systemName: directory ? (expanded ? "folder.fill" : "folder") : "doc.text")
                        .foregroundStyle(tint).padding(.leading, directory ? 0 : 21)
                    if depth == 0 { Text(key).font(.strong).foregroundStyle(tint) }
                    Text(title).font(directory ? .strong : .page).lineLimit(1).truncationMode(.middle)
                    Spacer(minLength: 4)
                    Text(count).font(.small).foregroundStyle(Palette.dim).fixedSize()
                }
                .padding(.leading, CGFloat(depth) * 21).contentShape(.rect)
            }
            .buttonStyle(.plain)
            .help(path)
            Text(size).font(depth == 0 ? .strong : .small).foregroundStyle(depth == 0 ? Palette.text : Palette.dim)
                .frame(width: 92, alignment: .trailing)
            Button { act(.reveal(folder: key)) } label: {
                Image(systemName: "arrow.up.forward.square").frame(width: 106, height: 28).contentShape(.rect)
            }
            .buttonStyle(.plain).foregroundStyle(Palette.dim).help("Show in folder · \(path)")
            .accessibilityLabel("Show in folder · \(key)")
        }
        .frame(height: depth == 0 ? Metrics.folderHeight - 1 : Metrics.fileHeight - 1)
        .padding(.horizontal, 16).background(background)
        .overlay(alignment: .bottom) { if depth == 0 { Palette.line.frame(height: 1) } }
        .overlay(alignment: .leading) { if depth == 0 && expanded { Palette.accent.frame(width: 3) } }
        .onHover { hovered = $0 }
    }
}
