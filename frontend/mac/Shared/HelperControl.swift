import Backend
import SwiftUI

/// The same helper action beside a lane and in its computer's settings.
public struct HelperButton: View {
    let control: HelperControl
    let action: (Bool) -> Void

    public init(_ control: HelperControl, action: @escaping (Bool) -> Void) {
        self.control = control
        self.action = action
    }

    public var body: some View {
        Button(control.label) { action(control.connect) }
            .buttonStyle(PlainButton())
            .font(.small)
            .foregroundStyle(control.enabled ? Palette.text : Palette.dim)
            .disabled(!control.enabled)
            .help(control.hint)
            .accessibilityHint(control.hint)
    }
}
