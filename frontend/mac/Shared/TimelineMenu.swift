import Backend
import SwiftUI

public struct TimelineMenu: View {
    let options: TimelineOptions
    let act: (QueueIntent) -> Void

    public init(options: TimelineOptions, act: @escaping (QueueIntent) -> Void) {
        self.options = options
        self.act = act
    }

    public var body: some View {
        Menu {
            ForEach(options.spans, id: \.minutes) { span in
                Button { act(.span(minutes: span.minutes)) } label: {
                    if span.choice.picked { Label(span.choice.name, systemImage: "checkmark") }
                    else { Text(span.choice.name) }
                }
            }
        } label: {
            Label(options.spans.first { $0.choice.picked }?.choice.name ?? options.customSpan, systemImage: "clock")
        }
        .frame(width: 120)
        .accessibilityLabel("Timeline range")
    }
}
