import Backend
import Shared
import SwiftUI

/// Hovering a bar also highlights its progress and the matching queue row.
struct ClipButton: View {
    let box: ClipBox
    let showNow: Bool
    @Binding var hovered: String?
    let inspect: (String) -> Void
    let act: Act

    private var clip: Clip { box.clip }
    private var kind: ClipBox.Kind { box.kind }
    private var hue: Color { Palette.hue(clip.hue) }
    private var ink: Color { hue.on(.white, 0.46) }
    private var highlighted: Bool { clip.picked || hovered == clip.entry }
    private var shape: UnevenRoundedRectangle {
        let leading: CGFloat = showNow && kind == .progress ? 0 : 3
        let trailing: CGFloat = showNow && kind == .history && clip.look == .running ? 0 : 3
        return UnevenRoundedRectangle(topLeadingRadius: leading, bottomLeadingRadius: leading,
                                      bottomTrailingRadius: trailing, topTrailingRadius: trailing)
    }

    var body: some View {
        let rect = box.frame
        button {
            ZStack {
                background
                if box.callout == nil { labels }
            }
            .frame(width: rect.width, height: rect.height)
            .clipShape(shape)
            .overlay(shape.strokeBorder(border, style: .init(lineWidth: highlighted ? 2 : 1,
                                                             dash: kind == .next ? [4, 3] : [])))
            .contentShape(.rect)
        }
        .offset(x: rect.minX, y: rect.minY)
        .zIndex(highlighted ? 1 : 0)

        if let label = box.callout {
            Path { path in
                path.move(to: CGPoint(x: rect.midX, y: rect.midY))
                path.addLine(to: CGPoint(x: label.midX, y: label.midY))
            }
            .stroke(hue, lineWidth: 1)
            .allowsHitTesting(false)
            button {
                number.frame(width: label.width, height: label.height)
                    .background(highlighted ? Palette.hover : Palette.panel, in: .rect(cornerRadius: 3))
                    .contentShape(.rect)
            }
            .offset(x: label.minX, y: label.minY)
            .zIndex(2)
            .accessibilityHidden(true)
        }
    }

    private func button<Content: View>(@ViewBuilder label: () -> Content) -> some View {
        Button(action: { act(.open(id: clip.job)) }, label: label)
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

    private var number: some View {
        Text(box.text).font(.system(size: 13, weight: .semibold).monospacedDigit())
            .foregroundStyle(ink).fixedSize()
    }

    @ViewBuilder private var labels: some View {
        if box.rotated {
            number.rotationEffect(.degrees(-90))
        } else if kind == .progress || box.frame.width < box.textWidth + 72 {
            number
        } else {
            HStack(spacing: 5) {
                number
                if let full = clip.names.first, full.hasPrefix(box.text + " · ") {
                    Text(String(full.dropFirst(box.text.count + 3))).lineLimit(1)
                        .font(.system(size: 13)).foregroundStyle(Palette.text)
                }
                Spacer(minLength: 0)
                if box.frame.width > 225 { Text(clip.cores).font(.system(size: 12)).fixedSize() }
                if kind == .next { PriorityMark(clip.priorityHue) }
            }
            .padding(.horizontal, 6)
        }
    }

    private var background: Color {
        if kind == .progress { return hue.on(Palette.panel, 0.14) }
        if kind == .next { return hue.on(Palette.page, 0.09) }
        return switch clip.look {
        case .failed: Color(hex: 0x5a1d25)
        case .stopped: Color(hex: 0x232a35)
        default: hue.on(Palette.panel, clip.look == .running ? 0.22 : 0.11)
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
}
