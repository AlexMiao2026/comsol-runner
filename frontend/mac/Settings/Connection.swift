import Backend
import Shared
import SwiftUI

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
    let form: NewComputer?
    let act: (SettingsIntent) -> Void
    @State private var name = ""
    @State private var address = ""

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            if let form {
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
            } else {
                Button { act(.adding(open: true)) } label: {
                    Label("Add a computer", systemImage: "plus")
                        .frame(maxWidth: .infinity)
                        .contentShape(.rect)
                }
                .buttonStyle(.plain)
            }
        }
        .disabled(form?.connecting == true)
        .onChange(of: form == nil) { name = ""; address = "" }
        .padding(20)
        .background(Palette.panel, in: .rect(cornerRadius: 10))
        .overlay(RoundedRectangle(cornerRadius: 10).strokeBorder(Palette.edge, style: .init(dash: [4])))
    }
}
