import Backend
import Files
import Queue
import Jobs
import Projects
import Settings
import Shared
import SwiftUI

/// The frame around the pages: their names, the time, whether the engine answers, and the note after a change.
struct WindowFrame: View {
    let view: WindowView?
    let send: (Intent) -> Void

    @State private var folded = false

    var body: some View {
        GeometryReader { bounds in
            let narrow = bounds.size.width < 1050
            let compact = bounds.size.width < 1300
            HStack(spacing: 0) {
                if let view {
                    if !narrow {
                        Rail(view: view, compact: compact || folded, locked: compact, toggle: { folded.toggle() }, send: send).equatable()
                    }
                    VStack(spacing: 0) {
                        if narrow { top(view) }
                        if let lost = view.lost { line(lost) }
                        if let tab = view.tabs.first(where: { $0.choice.picked }), tab.page != .queue {
                            Text(tab.choice.name).font(.system(size: 24, weight: .semibold))
                                .frame(maxWidth: .infinity, alignment: .leading).padding(.vertical, 14).padding(.leading, 6)
                        }
                        page(view.page, options: view.timelineOptions)
                            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
                    }
                    .padding(.horizontal, narrow ? 0 : 12).padding(.bottom, narrow ? 0 : 12)
                }
            }
        }
        .background(Palette.page)
        .foregroundStyle(Palette.text)
        .font(.page.monospacedDigit())
        .navigationTitle(view?.title ?? "COMSOL runner")
        .safeAreaInset(edge: .bottom, spacing: 0) {
            if let note = view?.note {
                bubble(note).padding(.horizontal, 24).padding(.vertical, 8)
                    .frame(maxWidth: .infinity).background(Palette.page)
            }
        }
    }

    private func top(_ view: WindowView) -> some View {
        HStack(spacing: 4) {
            ForEach(view.tabs, id: \.page) { tab in
                Button(tab.choice.name) { send(.show(page: tab.page)) }
                    .buttonStyle(PlainButton(picked: tab.choice.picked))
                    .accessibilityAddTraits(tab.choice.picked ? .isSelected : [])
            }
            Spacer()
            Text(view.example ? "Preview · Sample data" : view.clock).font(.small).foregroundStyle(Palette.dim)
        }.padding(.horizontal, 14).frame(height: 42).background(Palette.sidebar)
    }

    private func line(_ lost: Lost) -> some View {
        HStack(spacing: 16) {
            Text(lost.text)
            if !lost.start.isEmpty {
                Button(lost.start) { send(.startEngine) }.buttonStyle(PlainButton())
            }
            Spacer()
        }
        .padding(.horizontal, 20)
        .padding(.vertical, 7)
        .background(Palette.badFill)
    }

    @ViewBuilder
    private func page(_ page: Page?, options: TimelineOptions) -> some View {
        switch page {
        case .queue(let view):
            QueuePage(view: view, options: options, jobs: { send(.jobs($0)) }) { send(.queue($0)) }
        case .projects(let view):
            ProjectsPage(view: view, send: send)
        case .jobs(let view):
            JobsPage(view: view, send: send)
        case .files(let view): FilesPage(view: view) { send(.files($0)) }
        case .settings(let view): SettingsPage(view: view, timelineOptions: options, timeline: { send(.queue($0)) }) { send(.settings($0)) }.id(view.visit)
        case nil: EmptyView()
        }
    }

    private func bubble(_ note: Note) -> some View {
        HStack(spacing: 14) {
            Text(note.text).foregroundStyle(note.bad ? Color(hex: 0xffd9d9) : Palette.text)
            if let number = note.undo {
                Button("Undo") { send(.undo(number: number)) }
                    .buttonStyle(PlainButton())
                    .id(number)
            }
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 8)
        .background(Color(hex: note.bad ? 0x5a1d25 : 0x2b3647), in: .rect(cornerRadius: 8))
        .overlay(RoundedRectangle(cornerRadius: 8).strokeBorder(Color(hex: note.bad ? 0xb8464f : 0x4b5b73)))
        .modifier(NoteGlass())
        .shadow(color: .black.opacity(0.6), radius: 14, y: 8)
    }
}

private struct NoteGlass: ViewModifier {
    @ViewBuilder func body(content: Content) -> some View {
        if #available(macOS 26, *) {
            content.glassEffect(.regular, in: .rect(cornerRadius: 8))
        } else {
            content
        }
    }
}
