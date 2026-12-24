import SwiftUI

/// A partial selection becomes a full one on click.
public struct Tick: View {
    let label: String
    let checked: Bool
    let mixed: Bool
    let set: (Bool) -> Void

    public init(_ label: String, checked: Bool, mixed: Bool = false, set: @escaping (Bool) -> Void) {
        self.label = label
        self.checked = checked
        self.mixed = mixed
        self.set = set
    }

    public var body: some View {
        Toggle(label, isOn: Binding(get: { checked }, set: { set($0) }))
            .toggleStyle(.checkbox)
            .labelsHidden()
            .tint(Palette.accent)
            .overlay {
                if mixed {
                    Image(systemName: "minus.square.fill")
                        .font(.system(size: 15))
                        .symbolRenderingMode(.palette)
                        .foregroundStyle(Palette.page, Palette.accent)
                        .allowsHitTesting(false)
                }
            }
            .accessibilityLabel(label)
            .accessibilityValue(mixed ? "Partly ticked" : checked ? "Ticked" : "Not ticked")
            .help(label)
    }
}
