import AppKit
import Backend
import Shared
import SwiftUI

struct CleaningBar: View {
    let view: FilesView
    let act: (FilesIntent) -> Void
    @State private var copyResult = ""
    private var cleaning: Cleaning { view.cleaning }

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 10) {
                Text(cleaning.text).font(.strong)
                Text(cleaning.size).font(.small).foregroundStyle(Palette.dim)
                if !cleaning.paths.isEmpty {
                    Button("Clear") { act(.tickAll(picked: false)) }.buttonStyle(.plain).foregroundStyle(Palette.accent)
                }
                Spacer(minLength: 0)
                SearchField(text: view.find, hint: "Find jobs or files") { act(.find(text: $0)) }
                Picker("File view", selection: Binding(
                    get: { view.list != nil }, set: { act(.layout(list: $0)) }
                )) {
                    Text("List").tag(true)
                    Text("Tree").tag(false)
                }.labelsHidden().pickerStyle(.segmented).fixedSize()
                options
                Button {
                    let board = NSPasteboard.general
                    board.clearContents()
                    copyResult = board.setString(cleaning.paths, forType: .string) ? "Copied" : "Copy failed"
                } label: {
                    Label(copyResult.isEmpty ? "Copy path" : copyResult, systemImage: "doc.on.doc")
                }
                .buttonStyle(PlainButton()).disabled(cleaning.paths.isEmpty)
                .onChange(of: cleaning.paths) { copyResult = "" }
                Button { act(.preview) } label: { Label("Remove", systemImage: "trash") }
                    .buttonStyle(PlainButton()).foregroundStyle(cleaning.canPreview ? Palette.bad : Palette.dim)
                    .disabled(!cleaning.canPreview)
            }
            if !cleaning.active.isEmpty { Text(cleaning.active).foregroundStyle(Palette.dim) }
            if !cleaning.warning.isEmpty {
                HStack {
                    Text(cleaning.warning).foregroundStyle(Palette.warn)
                    Toggle("Include uncollected results", isOn: Binding(
                        get: { cleaning.unfetched }, set: { act(.unfetched(include: $0)) }
                    ))
                }
            }
            if !cleaning.busy.isEmpty { Text(cleaning.busy) }
            if !cleaning.error.isEmpty { Text(cleaning.error).foregroundStyle(Palette.bad).textSelection(.enabled) }
        }
        .padding(.horizontal, 16).padding(.vertical, 10)
    }

    private var options: some View {
        Menu {
            Text("\(view.total) in job folders · \(view.free)")
            Picker("Project", selection: Binding(
                get: { view.projects.firstIndex { $0.picked } ?? 0 },
                set: { act(.project(name: $0 == 0 ? nil : view.projects[$0].name)) }
            )) {
                ForEach(Array(view.projects.enumerated()), id: \.offset) { place, choice in Text(choice.name).tag(place) }
            }
            Button("Tree · Newest first") { act(.sort(order: .newest)) }
            ForEach(view.columns, id: \.order) { column in
                Button("Sort by \(column.name) · \(column.size)") { act(.sort(order: column.order)) }
            }
            if !cleaning.kinds.isEmpty {
                Section("Limit selection to") {
                    ForEach(cleaning.kinds, id: \.order) { kind in
                        Toggle("\(kind.name) · \(kind.size)", isOn: Binding(
                            get: { kind.picked }, set: { act(.kind(order: kind.order, picked: $0)) }
                        )).disabled(!kind.enabled)
                    }
                }
            }
        } label: { Image(systemName: "ellipsis.circle") }
        .fixedSize().accessibilityLabel("File options")
    }
}

struct RemovalSheet: View {
    let preview: CleanPreview
    let act: (FilesIntent) -> Void
    @State private var expanded = true
    @FocusState private var cancelFocused: Bool

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack {
                Image(systemName: "trash").foregroundStyle(Palette.bad)
                Text(preview.action + (preview.confirmation == nil ? "" : "?")).font(.system(size: 16, weight: .semibold))
            }
            Text(preview.summary).foregroundStyle(Palette.dim)
            DisclosureGroup("Selected paths", isExpanded: $expanded) {
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 4) {
                        ForEach(preview.files, id: \.self) { file in Text(file) }
                        ForEach(Array(preview.notes.enumerated()), id: \.offset) { _, note in
                            Text(note).foregroundStyle(Palette.warn)
                        }
                    }
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .textSelection(.enabled)
                }
                .frame(height: min(240, CGFloat(preview.files.count + preview.notes.count) * 22 + 12))
            }
            .font(.small).padding(12).background(Palette.panel, in: .rect(cornerRadius: 9))
            HStack {
                Spacer()
                Button("Cancel") { act(.cancel) }
                    .keyboardShortcut(.defaultAction).focused($cancelFocused)
                if let confirmation = preview.confirmation {
                    Button(preview.action, role: .destructive) { act(.delete(confirmation: confirmation)) }
                        .buttonStyle(.borderedProminent).tint(Palette.bad).foregroundStyle(Palette.page)
                }
            }
            .padding(.top, 5)
        }
        .padding(20).frame(width: 436).background(Palette.raised)
        .onAppear { cancelFocused = true }
        .onExitCommand { act(.cancel) }
    }
}
