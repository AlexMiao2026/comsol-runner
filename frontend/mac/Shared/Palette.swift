import SwiftUI

extension Palette {
    public static func hue(_ number: some BinaryInteger) -> Color {
        hues[min(Int(number), hues.count - 1)]
    }
}

extension Color {
    public init(hex: Int) {
        let part = { (shift: Int) in Double((hex >> shift) & 0xff) / 255 }
        self.init(.sRGB, red: part(16), green: part(8), blue: part(0))
    }

    /// So much of this colour, the rest is the other one. As `color-mix(in oklab, …)` in the design.
    public func on(_ other: Color, _ share: Double) -> Color {
        other.mix(with: self, by: share, in: .perceptual)
    }
}
