import AppKit
import Backend
import Shared
import SwiftUI

/// A run may occupy several bands. Hovering one lights up the others and its row.
struct ClipButton: View {
    enum Kind { case history, progress, next }

    let clip: Clip
    let kind: Kind
    let showNow: Bool
    let width: CGFloat
    let height: CGFloat
    @Binding var hovered: String?
    let inspect: (String) -> Void
    let act: Act

    private var hue: Color { Palette.hue(clip.hue) }
    private var highlighted: Bool { clip.picked || hovered == clip.entry }
    private var shape: UnevenRoundedRectangle {
        let leading: CGFloat = showNow && kind == .progress ? 0 : 3
        let trailing: CGFloat = showNow && kind == .history && clip.look == .running ? 0 : 3
        return UnevenRoundedRectangle(topLeadingRadius: leading, bottomLeadingRadius: leading,
                                      bottomTrailingRadius: trailing, topTrailingRadius: trailing)
    }

    var body: some View {
        Button { act(.open(id: clip.job)) } label: {
            ZStack(alignment: .leading) {
                background
                if kind == .progress {
                    Text("\(clip.percent)%").font(.strong.monospacedDigit()).foregroundStyle(.white)
                        .frame(maxWidth: .infinity)
                } else if height >= 14, width >= 16 {
                    labels.padding(.horizontal, 5)
                    if kind == .next {
                        PriorityMark(clip.priorityHue).padding(.trailing, 5).frame(maxWidth: .infinity, alignment: .trailing)
                    }
                }
            }
            .frame(width: width, height: height, alignment: .leading)
            .clipShape(shape)
            .overlay(shape.strokeBorder(border, style: .init(lineWidth: highlighted ? 2 : 1,
                                                             dash: kind == .next ? [4, 3] : [])))
            .contentShape(.rect)
        }
        .buttonStyle(.plain)
        .contextMenu {
            JobMenu(title: clip.job, controls: clip.menu, inspect: { inspect(clip.job) }, act: act)
        }
        .onHover { inside in
            if inside { hovered = clip.entry }
            else if hovered == clip.entry { hovered = nil }
        }
        .help(clip.about)
        .accessibilityLabel(clip.about)
        .accessibilityHint(clip.picked ? "Hide preview" : "Preview in the queue")
        .accessibilityAddTraits(clip.picked ? .isSelected : [])
    }

    private var labels: some View {
        let room = width - (kind == .next ? 27 : 10)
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
        if kind == .progress { return hue.on(Palette.panel, 0.47) }
        if kind == .next { return hue.on(Palette.panel, 0.14) }
        return switch clip.look {
        case .failed: Color(hex: 0x5a1d25)
        case .stopped: Color(hex: 0x232a35)
        default: hue.on(Palette.panel, 0.35)
        }
    }

    private var border: Color {
        if highlighted { return .white }
        if clip.warned { return Palette.warn }
        if kind == .next { return hue.on(.white, 0.77) }
        return switch clip.look {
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
