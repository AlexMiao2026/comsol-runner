import Backend
import Shared
import SwiftUI

/// A clip edits one run. A row can edit the whole group while previewing one run.
struct JobMenu: View {
    let title: String
    let controls: QueueControls?
    let inspect: () -> Void
    let act: Act

    var body: some View {
        Text(title)
        Button("Open in Jobs", systemImage: "arrow.up.right", action: inspect)
        if let controls, !controls.fields.isEmpty {
            Divider()
            ForEach(controls.fields, id: \.kind) { field in
                FieldMenu(field: field, expected: controls.expected, act: act).submenu
            }
        }
    }
}
