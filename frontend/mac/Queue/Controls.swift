import Backend
import Shared
import SwiftUI

extension View {
    @ViewBuilder func priorityTint(_ number: UInt8?) -> some View {
        if let number {
            let hue = Palette.hue(number)
            self.font(.strong)
                .foregroundStyle(hue.on(.white, 0.45))
                .padding(.horizontal, 5)
                .background(hue.on(Palette.panel, 0.18), in: .rect(cornerRadius: 6))
        } else { self }
    }
}

/// Use each option's own edit, even for an automatic value or a mixed selection.
struct FieldMenu: View {
    let field: QueueField
    let target: String?
    let act: Act

    var body: some View {
        let option = field.options.first { $0.picked }
        let selected = option?.name ?? ""
        Menu {
            ForEach(Array(field.options.enumerated()), id: \.offset) { _, option in
                if let edit = option.edit {
                    Button { act(.edit(target: target, value: edit)) } label: {
                        if option.picked { Label(option.name, systemImage: "checkmark") }
                        else { Text(option.name) }
                    }
                } else {
                    Text(option.name)
                }
            }
        } label: {
            HStack(spacing: 3) {
                Text(selected).lineLimit(2)
                Image(systemName: "chevron.down").font(.system(size: 11)).foregroundStyle(Palette.dim)
            }
            .padding(.vertical, 4)
            .priorityTint(option?.hue)
            .contentShape(.rect)
        }
        .menuStyle(.borderlessButton)
        .menuIndicator(.hidden)
        .fixedSize(horizontal: false, vertical: true)
        .accessibilityLabel(field.label)
        .accessibilityValue(selected)
        .help("\(field.label): \(selected)")
    }
}

struct Commands: View {
    let controls: QueueControls
    let act: Act
    var compact = false

    var body: some View {
        ForEach(controls.buttons, id: \.command) { button in
            let send = { act(.command(target: controls.target, command: button.command)) }
            if compact {
                Button(action: send) {
                    Image(systemName: symbol(button.command)).frame(width: 28, height: 28).contentShape(.rect)
                }
                .buttonStyle(.plain)
                .foregroundStyle(button.danger ? Palette.bad : Palette.dim)
                .help(button.label).accessibilityLabel(button.label)
            } else {
                Button(button.label, action: send)
                    .buttonStyle(PlainButton())
                    .foregroundStyle(button.danger ? Palette.bad : Palette.text)
            }
        }
    }

    private func symbol(_ command: QueueCommand) -> String {
        switch command {
        case .remove: "xmark"
        case .again: "arrow.clockwise"
        case .stop: "stop"
        case .pause: "pause"
        case .resume: "play"
        case .startNext: "forward.end"
        }
    }
}

/// The same strip for a job, a run or several ticked jobs.
struct ControlStrip: View {
    let controls: QueueControls
    let act: Act

    var body: some View {
        ForEach(controls.fields, id: \.kind) { field in
            HStack(spacing: 5) {
                Text(field.label).foregroundStyle(Palette.dim)
                FieldMenu(field: field, target: controls.target, act: act).frame(maxWidth: 170)
            }
            .padding(.horizontal, 7)
            .frame(minHeight: 28)
            .background(Palette.raised, in: .rect(cornerRadius: 6))
        }
        if let keep = controls.keep {
            HStack(spacing: 5) {
                Tick("Keep solved model", checked: keep.checked, mixed: keep.mixed) {
                    act(.edit(target: controls.target, value: .keep(keep: $0)))
                }
                Text("Keep solved model")
            }
            .frame(minHeight: 28)
        }
        Commands(controls: controls, act: act)
    }
}

struct StopSheet: View {
    let prompt: StopPrompt
    let act: Act
    @State private var note = ""

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text(prompt.title).font(.system(size: 18, weight: .semibold))
            Text(prompt.text)
            Text(prompt.label).foregroundStyle(Palette.dim)
            TextField(prompt.label, text: $note).labelsHidden().textFieldStyle(.roundedBorder)
                .onChange(of: note) { note = String(note.prefix(200)) }
            HStack(spacing: 8) {
                Button("Cancel") { act(.cancelStop) }.keyboardShortcut(.cancelAction)
                Spacer()
                Button("Stop, keep nothing") { act(.confirmStop(keep: false, note: note)) }
                    .foregroundStyle(Palette.bad)
                Button("Stop, keep the solved steps") { act(.confirmStop(keep: true, note: note)) }
                    .foregroundStyle(Palette.bad)
            }
            .buttonStyle(PlainButton())
        }
        .font(.page)
        .foregroundStyle(Palette.text)
        .padding(22)
        .frame(width: 560)
        .background(Palette.panel)
        .interactiveDismissDisabled()
    }
}
