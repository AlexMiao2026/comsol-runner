import Backend
import Shared
import SwiftUI

struct RegisterProject: View {
    let act: (SettingsIntent) -> Void
    @State private var name = ""
    @State private var code = ""

    var body: some View {
        settingsGroup("Register a project", "folder.badge.plus") {
            LabeledContent("Project name") { TextField("Project name", text: $name).labelsHidden() }
            LabeledContent("Code") { TextField("Code", text: $code).labelsHidden() }
            Button("Register") { act(.registerProject(name: name, code: code)) }
                .buttonStyle(PlainButton())
                .disabled(name.isEmpty || code.isEmpty)
        }
    }
}

struct MachineCodeField: View {
    let card: Card
    let hint: String
    let act: (SettingsIntent) -> Void
    @State private var draft: String?

    var body: some View {
        let code = Binding(get: { draft ?? card.code ?? "" }, set: { draft = $0 })
        settingsGroup("Machine code", card.system.symbol) {
            Text(hint).font(.small).foregroundStyle(Palette.dim)
            LabeledContent("Code") { TextField("Code", text: code).labelsHidden() }
            Button("Save") { act(.machineCode(machine: card.id, code: code.wrappedValue)) }
                .buttonStyle(PlainButton())
                .disabled(code.wrappedValue.isEmpty)
        }
    }
}

/// Keep a draft while typing. When it is sent, show only the value reported by the engine.
struct ConnectionField: View {
    let label: String
    let value: String
    let save: (String) -> Void
    @State private var draft: String?
    @FocusState private var active: Bool

    var body: some View {
        TextField(label, text: Binding(get: { draft ?? value }, set: { draft = $0 }))
            .textFieldStyle(.roundedBorder)
            .focused($active)
            .help(value)
            .onSubmit { active = false }
            .onExitCommand { draft = nil; active = false }
            .onChange(of: active) {
                if !active, let draft {
                    self.draft = nil
                    if draft != value { save(draft) }
                }
            }
    }
}

struct AddComputer: View {
    let form: NewComputer
    let act: (SettingsIntent) -> Void
    @State private var name = ""
    @State private var address = ""

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text("Add a computer").font(.system(size: 18, weight: .semibold))
            LabeledContent("Name") { TextField("Name", text: $name).labelsHidden() }
            LabeledContent("SSH address") { TextField("SSH address", text: $address).labelsHidden() }
            Text(form.help).foregroundStyle(Palette.dim)
            HStack {
                Spacer()
                Button("Cancel") { act(.adding(open: false)) }.keyboardShortcut(.cancelAction)
                Button(form.connecting ? "Connecting…" : "Connect") {
                    act(.add(name: name, address: address))
                }
                .keyboardShortcut(.defaultAction)
            }
            .buttonStyle(PlainButton())
        }
        .disabled(form.connecting)
        .padding(20)
        .background(Palette.panel, in: .rect(cornerRadius: 10))
        .overlay(RoundedRectangle(cornerRadius: 10).strokeBorder(Palette.edge, style: .init(dash: [4])))
    }
}
