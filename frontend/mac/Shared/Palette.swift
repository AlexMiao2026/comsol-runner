import SwiftUI

/// The colours of the design, `design/shared/look.css`. tools/check.py compares them.
public enum Palette {
    public static let page = Color(hex: 0x19191e)
    public static let panel = Color(hex: 0x24232b)
    public static let raised = Color(hex: 0x35343c)
    public static let hover = Color(hex: 0x414047)
    public static let line = Color(hex: 0x46444c)
    public static let edge = Color(hex: 0x55545c)
    public static let text = Color(hex: 0xf5f5fa)
    public static let dim = Color(hex: 0xc2c2cc)
    public static let accent = Color(hex: 0x8fb9ff)
    public static let ok = Color(hex: 0x58e2cb)
    public static let warn = Color(hex: 0xffd066)
    public static let bad = Color(hex: 0xff989b)
    public static let badFill = Color(hex: 0x45191f)
    public static let priorityLow = Color(hex: 0xb7c3d4)
    public static let priorityMid = Color(hex: 0x7dd2fb)
    public static let priorityHigh = Color(hex: 0xc5a1ff)
    public static let priorityCutoff = Color(hex: 0xff90ca)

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
