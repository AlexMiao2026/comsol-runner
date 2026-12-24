import AppKit
import Backend
import Shared
import SwiftUI

/// A run may occupy several bands. Hovering one lights up the others and its row.
struct ClipButton: View {
    let clip: Clip
    let width: CGFloat
    let height: CGFloat
    @Binding var hovered: String?
    let act: Act

    private var hue: Color { Palette.hue(clip.hue) }
    private var highlighted: Bool { clip.picked || hovered == clip.entry }

    var body: some View {
        Button { act(.open(id: clip.job)) } label: {
            ZStack(alignment: .leading) {
                background
                if height >= 14, width >= 16 {
                    labels.padding(.horizontal, 5)
                }
            }
            .frame(width: width, height: height, alignment: .leading)
            .clipShape(.rect(cornerRadius: 3))
            .overlay(RoundedRectangle(cornerRadius: 3).strokeBorder(border, lineWidth: highlighted ? 2 : 1))
            .contentShape(.rect)
        }
        .buttonStyle(.plain)
        .onHover { inside in
            if inside { hovered = clip.entry }
            else if hovered == clip.entry { hovered = nil }
        }
        .help(clip.about)
        .accessibilityLabel(clip.about)
        .accessibilityAddTraits(clip.picked ? .isSelected : [])
    }

    private var labels: some View {
        let room = width - 10
        let name = clip.names.first { TextWidth.of($0) <= room }
        return VStack(alignment: .leading, spacing: 0) {
            if let name {
                Text(name).font(.small.weight(.semibold))
                if height >= 30, let more = clip.more.first(where: { TextWidth.of($0, .regular) <= room }) {
                    Text(more).font(.small)
                }
            }
        }
        .foregroundStyle(ink)
        .lineLimit(1)
        .fixedSize()
    }

    private var background: Color {
        switch clip.look {
        case .running: hue.on(Palette.panel, 0.48)
        case .failed: Color(hex: 0x5a1d25)
        case .stopped: Color(hex: 0x232a35)
        default: hue.on(Palette.panel, 0.26)
        }
    }

    private var border: Color {
        if highlighted { return .white }
        if clip.warned { return Palette.warn }
        return switch clip.look {
        case .running: hue.on(.white, 0.65)
        case .failed: Color(hex: 0xb8464f)
        case .stopped: clip.look.color
        default: hue
        }
    }

    private var ink: Color {
        switch clip.look {
        case .failed: Color(hex: 0xffd0d0)
        case .stopped: Palette.dim
        default: .white
        }
    }
}

@MainActor
private enum TextWidth {
    private struct Written: Hashable {
        let text: String
        let weight: NSFont.Weight
    }

    private static var known: [Written: CGFloat] = [:]

    /// Of its widest line.
    static func of(_ text: String, _ weight: NSFont.Weight = .semibold) -> CGFloat {
        let written = Written(text: text, weight: weight)
        if let width = known[written] { return width }
        if known.count > 5000 { known = [:] }
        let font = NSFont.monospacedDigitSystemFont(ofSize: 12, weight: weight)
        let lines = text.split(separator: "\n", omittingEmptySubsequences: false)
        let width = lines.map { (String($0) as NSString).size(withAttributes: [.font: font]).width }.max() ?? 0
        known[written] = width
        return width
    }
}
