import Backend
import Shared
import SwiftUI

struct FileTable: View {
    let data: FileList
    let cleaning: Cleaning
    let act: (FilesIntent) -> Void

    private let columns: [(FileOrder, String, CGFloat)] = [
        (.name, "Name", 0), (.type, "Type", 58), (.project, "Project", 105), (.job, "Job", 105),
        (.category, "Category", 94), (.size, "Size", 77), (.created, "Created", 140), (.modified, "Modified", 140)
    ]

    var body: some View {
        GeometryReader { bounds in
            let fixedWidth = columns.reduce(CGFloat(0)) { $0 + $1.2 } + 18 + 30 + 9 * 8 + 24
            let nameWidth = max(166, bounds.size.width - fixedWidth)
            ScrollView(.horizontal) {
                ScrollView {
                    LazyVStack(spacing: 0, pinnedViews: .sectionHeaders) {
                        Section {
                            if !data.message.isEmpty {
                                Text(data.message).foregroundStyle(Palette.dim).padding()
                            }
                            ForEach(data.lines, id: \.key) { file in
                                line(file, nameWidth)
                                Divider()
                            }
                        } header: { header(nameWidth) }
                    }
                    .font(.system(size: 12))
                }
                .frame(width: nameWidth + fixedWidth, height: bounds.size.height)
                .id(data.position)
            }
            .background(Palette.panel, in: .rect(cornerRadius: Metrics.radius))
            .clipShape(.rect(cornerRadius: Metrics.radius))
        }
        HStack {
            Spacer()
            Text(data.position).foregroundStyle(Palette.dim)
            Button("Previous files", systemImage: "arrow.left") { act(.step(forward: false)) }
                .disabled(!data.previous)
            Button("Next files", systemImage: "arrow.right") { act(.step(forward: true)) }
                .disabled(!data.next)
        }.labelStyle(.iconOnly).padding(.top, 8)
    }

    private func header(_ width: CGFloat) -> some View {
        HStack(spacing: 8) {
            Tick("Select all listed finished files", checked: cleaning.allTicked, mixed: cleaning.partlyTicked) {
                act(.tickAll(picked: $0))
            }.disabled(!cleaning.canTickAll).frame(width: 18)
            ForEach(columns, id: \.0) { order, title, size in
                Button(title + (data.order == order ? (data.descending ? " ↓" : " ↑") : " ↕")) {
                    act(.by(order: order))
                }.buttonStyle(.plain).foregroundStyle(data.order == order ? Palette.text : Palette.dim)
                    .frame(width: size == 0 ? width : size, alignment: .leading)
            }
            Color.clear.frame(width: 30, height: 1)
        }.padding(.horizontal, 12).frame(height: 38).background(Palette.raised)
    }

    private func line(_ file: FileLine, _ width: CGFloat) -> some View {
        HStack(spacing: 8) {
            Tick("Select \(file.key)", checked: file.ticked, mixed: false) { act(.tick(folder: file.key, picked: $0)) }
                .frame(width: 18)
            Button { act(.tick(folder: file.key, picked: !file.ticked)) } label: {
                HStack(spacing: 8) {
                    Image(systemName: "doc.text").foregroundStyle(Palette.hue(file.hue))
                    Text(file.name).font(.page).truncationMode(.middle)
                }.frame(width: width, alignment: .leading).contentShape(Rectangle())
            }.buttonStyle(.plain).help(file.path)
            Text(file.fileType).frame(width: 58, alignment: .leading).help(file.fileType)
            Text(file.project).frame(width: 105, alignment: .leading).help(file.project)
            Text(file.job).frame(width: 105, alignment: .leading).help(file.job + "\n" + file.path)
            Text(file.category).foregroundStyle(Palette.hue(file.hue)).frame(width: 94, alignment: .leading)
            Text(file.size).frame(width: 77, alignment: .leading)
            Text(file.created).foregroundStyle(Palette.dim).frame(width: 140, alignment: .leading)
            Text(file.modified).foregroundStyle(Palette.dim).frame(width: 140, alignment: .leading)
            Button { act(.reveal(folder: file.key)) } label: {
                Image(systemName: "arrow.up.forward.square").frame(width: 30, height: 28)
            }.buttonStyle(.plain).help("Show in folder · \(file.path)")
        }
        .lineLimit(1).padding(.horizontal, 12).frame(height: 40)
        .background(file.ticked ? Palette.accent.on(Palette.panel, 0.09) : Palette.panel)
    }
}
