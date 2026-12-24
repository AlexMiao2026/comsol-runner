import Backend
import SwiftUI

extension Look {
    public var symbol: String {
        switch self {
        case .running: "play.fill"
        case .waiting: "clock"
        case .paused: "pause"
        case .done: "checkmark"
        case .failed: "xmark"
        case .stopped: "square"
        }
    }

    /// For counts and the bar below them.
    public var color: Color {
        switch self {
        case .running: Palette.accent
        case .waiting: Color(hex: 0x586882)
        case .paused: Palette.warn
        case .done: Color(hex: 0xb9c4d3)
        case .failed: Color(hex: 0xf0606b)
        case .stopped: Color(hex: 0x6b7789)
        }
    }
}

extension Tone {
    public var color: Color {
        switch self {
        case .good: Palette.ok
        case .plain: Palette.dim
        case .warn: Palette.warn
        case .bad: Palette.bad
        }
    }
}

extension System {
    public var symbol: String {
        switch self {
        case .windows: "desktopcomputer"
        case .mac: "laptopcomputer"
        case .linux: "server.rack"
        }
    }
}
