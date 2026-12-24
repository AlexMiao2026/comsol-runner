import Backend
import Files
import Queue
import Jobs
import Settings
import Shared
import SwiftUI

/// The frame around the pages: their names, the time, whether the engine answers, and the note after a change.
struct WindowFrame: View {
    let view: WindowView?
    let send: (Intent) -> Void

    var body: some View {
        VStack(spacing: 0) {
            if let view {
                top(view)
                if let lost = view.lost { line(lost) }
                page(view.page, options: view.timelineOptions)
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
        .background(Palette.page)
        .foregroundStyle(Palette.text)
        .font(.page.monospacedDigit())
        .navigationTitle(view?.title ?? "COMSOL runner")
        .safeAreaInset(edge: .bottom, spacing: 0) {
            if let note = view?.note {
                bubble(note).padding(.horizontal, 24).padding(.vertical, 8)
                    .frame(maxWidth: .infinity)
                    .background(Palette.page)
            }
        }
    }

    private func top(_ view: WindowView) -> some View {
        HStack(spacing: 2) {
            ForEach(view.tabs, id: \.page) { tab in
                Button { send(.show(page: tab.page)) } label: {
                    Text(tab.choice.name)
                        .font(.system(size: 13, weight: tab.choice.picked ? .semibold : .regular))
                        .foregroundStyle(tab.choice.picked ? Palette.text : Palette.dim)
                        .padding(.horizontal, 10)
                        .frame(height: 29)
                        .background(tab.choice.picked ? Palette.hover : Color.clear, in: .rect(cornerRadius: 7))
                        .contentShape(.rect)
                }
                .buttonStyle(.plain)
                .accessibilityAddTraits(tab.choice.picked ? .isSelected : [])
            }
            Spacer()
            if view.example {
                Text("Example").font(.small).foregroundStyle(Palette.dim).padding(.horizontal, 8).padding(.vertical, 2)
                    .overlay(RoundedRectangle(cornerRadius: 4).strokeBorder(Palette.edge, style: .init(dash: [3])))
                    .padding(.trailing, 12)
            }
            if case .queue(let queue) = view.page {
                TimelineControls(schedule: queue.schedule, options: view.timelineOptions) { send(.queue($0)) }
            } else {
                let color = view.lost == nil ? Palette.ok : Palette.bad
                Circle().fill(color).frame(width: 8, height: 8).padding(.trailing, 8)
                Text(view.clock).foregroundStyle(view.lost == nil ? Palette.dim : color)
            }
        }
        .padding(.horizontal, 18)
        .frame(height: 48)
        .background(Palette.panel)
        .overlay(alignment: .bottom) { Palette.line.frame(height: 1) }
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
        case .jobs(let view):
            JobsPage(view: view, send: send)
        case .files(let view): FilesPage(view: view) { send(.files($0)) }
        case .settings(let view): SettingsPage(view: view, timelineOptions: options, timeline: { send(.queue($0)) }) { send(.settings($0)) }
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
