import Backend
import SwiftUI

public typealias JobAction = (QueueIntent) -> Void

public extension View {
    @ViewBuilder func priorityTint(_ number: UInt8?) -> some View {
        if let number {
            let hue = PriorityMark.color(number)
            self.font(.strong)
                .foregroundStyle(hue)
                .padding(.horizontal, 5)
                .background(hue.on(Palette.panel, 0.18), in: .rect(cornerRadius: 6))
        } else { self }
    }
}

/// Use each option's own edit, even for an automatic value or a mixed selection.
public struct FieldMenu: View {
    let field: QueueField
    let expected: String
    let act: JobAction

    public init(field: QueueField, expected: String, act: @escaping JobAction) {
        self.field = field
        self.expected = expected
        self.act = act
    }

    private var option: QueueOption? { field.options.first { $0.picked } }
    private var selected: String { option?.name ?? "" }

    public var submenu: some View {
        Menu("\(field.label)  ·  \(selected)") {
            choices
            if !field.hint.isEmpty {
                Divider()
                Text(field.hint).foregroundStyle(Palette.warn)
            }
        }
    }

    private var choices: some View {
        ForEach(Array(field.options.enumerated()), id: \.offset) { _, option in
            if let edit = option.edit {
                Button {
                    if !option.picked { act(.edit(expected: expected, value: edit)) }
                } label: {
                    if option.picked { Label(option.name, systemImage: "checkmark") }
                    else { Text(option.name) }
                }
                .accessibilityAddTraits(option.picked ? .isSelected : [])
            } else {
                Text(option.name)
            }
        }
    }

    public var body: some View {
        let caption = HStack(spacing: 3) {
            if let hue = option?.hue { PriorityMark(hue) }
            Text(selected).lineLimit(1)
            Image(systemName: "chevron.down").font(.system(size: Metrics.labelSize)).foregroundStyle(Palette.dim)
        }
        .padding(.vertical, 4)
        .priorityTint(option?.hue)
        .contentShape(.rect)
        Menu {
            choices
        } label: {
            caption.hidden()
        }
        .menuStyle(.borderlessButton)
        .menuIndicator(.hidden)
        .fixedSize(horizontal: false, vertical: true)
        // AppKit draws menu labels in a single colour. Keep the system menu as the hit target.
        .overlay { caption.allowsHitTesting(false).accessibilityHidden(true) }
        .accessibilityLabel(field.label)
        .accessibilityValue(selected)
        .help(["\(field.label): \(selected)", field.hint].filter { !$0.isEmpty }.joined(separator: "\n"))
    }
}

public struct PriorityActions: View {
    let field: QueueField
    let id: String
    let expected: String
    let act: JobAction

    public init(field: QueueField, id: String, expected: String, act: @escaping JobAction) {
        self.field = field
        self.id = id
        self.expected = expected
        self.act = act
    }

    public var body: some View {
        Text("\(id) · \(field.label)").font(.strong)
        ForEach(Array(field.options.enumerated()), id: \.offset) { _, option in
            if let edit = option.edit {
                Button { act(.edit(expected: expected, value: edit)) } label: {
                    if let hue = option.hue { PriorityMark(hue) }
                    if option.picked { Label("Set to \(option.name)", systemImage: "checkmark") }
                    else { Text("Set to \(option.name)") }
                }
                .accessibilityAddTraits(option.picked ? .isSelected : [])
            }
        }
        if !field.hint.isEmpty {
            Divider()
            Text(field.hint).font(.small).foregroundStyle(Palette.warn)
        }
    }
}

public struct Commands: View {
    let controls: QueueControls
    let act: JobAction
    var compact = false

    public init(controls: QueueControls, act: @escaping JobAction, compact: Bool = false) {
        self.controls = controls
        self.act = act
        self.compact = compact
    }

    public var body: some View {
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

public struct ControlStrip: View {
    let controls: QueueControls
    let act: JobAction

    public init(controls: QueueControls, act: @escaping JobAction) {
        self.controls = controls
        self.act = act
    }

    public var body: some View {
        ForEach(controls.fields, id: \.kind) { field in
            HStack(spacing: 5) {
                Text(field.label).foregroundStyle(Palette.dim)
                FieldMenu(field: field, expected: controls.expected, act: act).frame(maxWidth: 170)
            }
            .padding(.horizontal, 7)
            .frame(minHeight: 28)
            .background(Palette.raised, in: .rect(cornerRadius: 6))
        }
        if let keep = controls.keep {
            HStack(spacing: 5) {
                Tick("Keep solved model", checked: keep.checked, mixed: keep.mixed) {
                    act(.edit(expected: controls.expected, value: .keep(keep: $0)))
                }
                // A press on the old selection must never finish on a new one.
                .id(controls.expected)
                Text("Keep solved model")
            }
            .frame(minHeight: 28)
        }
        Commands(controls: controls, act: act)
    }
}

public struct StopSheet: View {
    let prompt: StopPrompt
    let act: JobAction
    @State private var note = ""

    public init(prompt: StopPrompt, act: @escaping JobAction) {
        self.prompt = prompt
        self.act = act
    }

    public var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text(prompt.title).font(.system(size: 18, weight: .semibold))
            Text(prompt.text)
            Text(prompt.label).foregroundStyle(Palette.dim)
            TextField(prompt.label, text: $note).labelsHidden().textFieldStyle(.roundedBorder)
                .onChange(of: note) { note = String(note.prefix(200)) }
            HStack(spacing: 8) {
                Button("Cancel") { act(.cancelStop) }.keyboardShortcut(.cancelAction)
                Spacer()
                Button(prompt.canKeep ? "Stop, keep nothing" : "Stop") { act(.confirmStop(keep: false, note: note)) }
                    .foregroundStyle(Palette.bad)
                if prompt.canKeep {
                    Button("Stop, keep the solved steps") { act(.confirmStop(keep: true, note: note)) }
                        .foregroundStyle(Palette.bad)
                }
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
