import Backend
import Shared
import SwiftUI

/// The server supplies both the exact list and the confirmation for that particular preview.
struct CleaningBar: View {
    let cleaning: Cleaning
    let act: (FilesIntent) -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            Flow(gap: 10) {
                Text(cleaning.text).foregroundStyle(Palette.dim).frame(minHeight: 28)
                ForEach(Array(cleaning.kinds.enumerated()), id: \.element.order) { index, kind in
                    Button { act(.kind(order: kind.order, picked: !kind.picked)) } label: {
                        HStack(spacing: 5) {
                            RoundedRectangle(cornerRadius: 2).fill(Palette.hue(index)).frame(width: 10, height: 10)
                            Text(kind.name)
                            Text(kind.size).foregroundStyle(Palette.dim)
                        }
                    }
                    .buttonStyle(PlainButton(picked: kind.picked))
                    .accessibilityAddTraits(kind.picked ? .isSelected : [])
                    .disabled(!kind.enabled)
                }
                if !cleaning.kinds.isEmpty {
                    Button("Untick all") { act(.tickAll(picked: false)) }.buttonStyle(PlainButton())
                    Button("Preview") { act(.preview) }.buttonStyle(PlainButton()).disabled(!cleaning.canPreview)
                }
            }
            .disabled(!cleaning.busy.isEmpty)
            if !cleaning.warning.isEmpty {
                HStack {
                    Text(cleaning.warning).foregroundStyle(Palette.warn)
                    Toggle("Include uncollected results", isOn: Binding(
                        get: { cleaning.unfetched }, set: { act(.unfetched(include: $0)) }
                    ))
                    .disabled(!cleaning.busy.isEmpty)
                }
            }
            if !cleaning.busy.isEmpty { Text(cleaning.busy) }
            if !cleaning.error.isEmpty { Text(cleaning.error).foregroundStyle(Palette.bad).textSelection(.enabled) }
            if let preview = cleaning.preview { manifest(preview) }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.horizontal, 20)
        .padding(.vertical, 10)
        .overlay(alignment: .top) { Palette.line.frame(height: 1) }
    }

    private func manifest(_ preview: CleanPreview) -> some View {
        HStack(alignment: .top, spacing: 16) {
            Text(preview.summary).font(.strong)
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 3) {
                    ForEach(Array(preview.notes.enumerated()), id: \.offset) { _, note in
                        Text(note).foregroundStyle(Palette.warn)
                    }
                    ForEach(Array(preview.files.enumerated()), id: \.offset) { _, file in
                        Text(file).font(.code)
                    }
                }
                .textSelection(.enabled)
            }
            .frame(height: 92)
            .id(preview.confirmation)
            if let confirmation = preview.confirmation {
                Button("Delete listed files") { act(.delete(confirmation: confirmation)) }
                    .buttonStyle(PlainButton()).foregroundStyle(Palette.bad)
                    .id(confirmation)
            }
        }
        .padding(10)
        .background(Palette.panel, in: .rect(cornerRadius: 6))
    }
}
