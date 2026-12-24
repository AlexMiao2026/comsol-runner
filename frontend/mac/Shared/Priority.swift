import SwiftUI

public struct PriorityMark: View {
    let number: UInt8

    public init(_ number: UInt8) { self.number = number }

    public static func color(_ number: UInt8) -> Color {
        switch number {
        case 3: Palette.priorityCutoff
        case 2: Palette.priorityHigh
        case 0: Palette.priorityMid
        default: Palette.priorityLow
        }
    }

    public var body: some View {
        Group {
            if number == 3 {
                Image(systemName: "bolt.fill").resizable().scaledToFit().foregroundStyle(Palette.priorityCutoff)
            } else {
                HStack(alignment: .bottom, spacing: 1.5) {
                    ForEach(0..<3) { index in
                        let bars = number == 2 ? 3 : number == 0 ? 2 : 1
                        Rectangle().fill(index < bars ? Self.color(number) : Palette.edge)
                            .frame(width: 3, height: CGFloat(index * 3 + 5))
                    }
                }
            }
        }
        .frame(width: 12, height: 12)
        .accessibilityHidden(true)
    }
}
