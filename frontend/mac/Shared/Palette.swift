import SwiftUI

/// The colours of the design, `design/shared/look.css`. tools/check.py compares them.
public enum Palette {
    public static let page = Color(hex: 0x0b0e13)
    public static let panel = Color(hex: 0x11151c)
    public static let raised = Color(hex: 0x1a202a)
    public static let hover = Color(hex: 0x222a36)
    public static let line = Color(hex: 0x242c38)
    public static let edge = Color(hex: 0x3b4657)
    public static let text = Color(hex: 0xe9eef5)
    public static let dim = Color(hex: 0xa3afc0)
    public static let accent = Color(hex: 0x4aa8ff)
    public static let ok = Color(hex: 0x4fd08f)
    public static let warn = Color(hex: 0xf7bd45)
    public static let bad = Color(hex: 0xff8585)
    public static let badFill = Color(hex: 0x45191f)

    /// For projects and for kinds of files. The last one is for everything beyond.
    public static let hues = [0x2ea3f2, 0x10967a, 0x8a63dd, 0xe96bb2, 0xa8981f, 0x7c899c].map(Color.init(hex:))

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
