import SwiftUI

extension Font {
    public static let page = Font.system(size: Metrics.bodySize)
    public static let small = Font.system(size: Metrics.smallSize)
    public static let strong = Font.system(size: Metrics.bodySize, weight: .semibold)
    public static let code = Font.system(size: Metrics.smallSize, design: .monospaced)
}

public struct ExperimentHeading: View {
    let title: String

    public init(_ title: String) { self.title = title }

    public var body: some View {
        if !title.isEmpty {
            Text(title)
                .font(.small.weight(.semibold)).foregroundStyle(Palette.dim)
                .frame(maxWidth: .infinity, minHeight: 16, alignment: .leading)
                .padding(.horizontal, 12).padding(.vertical, 6)
                .accessibilityAddTraits(.isHeader)
        }
    }
}

public struct PlainButton: ButtonStyle {
    let picked: Bool
    @State private var hovered = false

    public init(picked: Bool = false) {
        self.picked = picked
    }

    public func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .fixedSize()
            .font(.small)
            .padding(.horizontal, 10)
            .frame(minHeight: 26)
            .background(picked || hovered ? Palette.hover : Palette.raised, in: .capsule)
            .overlay(Capsule().strokeBorder(picked ? Palette.accent : Palette.line))
            .contentShape(.rect)
            .onHover { hovered = $0 }
    }
}

/// Preserve the active draft across engine updates.
public struct SearchField: View {
    let text: String
    let hint: String
    let width: CGFloat
    let find: (String) -> Void
    @State private var typed = ""
    @FocusState private var active: Bool

    public init(text: String, hint: String, width: CGFloat = 210, find: @escaping (String) -> Void) {
        self.text = text
        self.hint = hint
        self.width = width
        self.find = find
    }

    public var body: some View {
        TextField("", text: $typed)
            .accessibilityLabel(hint)
            .overlay(alignment: .leading) {
                // AppKit dims native prompts even when they have an explicit foreground style.
                if typed.isEmpty {
                    Text(hint).foregroundStyle(Palette.dim).allowsHitTesting(false).accessibilityHidden(true)
                }
            }
            .textFieldStyle(.plain)
            .focused($active)
            .padding(.horizontal, 9)
            .frame(width: width, height: 28)
            .background(Palette.page, in: .rect(cornerRadius: 6))
            .overlay(RoundedRectangle(cornerRadius: 6).strokeBorder(active ? Palette.accent : Palette.edge))
            .onAppear { typed = text }
            .onChange(of: text) { if !active { typed = text } }
            .onChange(of: typed) { if typed != text { find(typed) } }
    }
}

public struct Flow: Layout {
    let gap: CGFloat

    public init(gap: CGFloat = 6) {
        self.gap = gap
    }

    public func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let places = place(subviews, width: proposal.width ?? .infinity)
        let right = places.map { $0.maxX }.max() ?? 0
        let bottom = places.map { $0.maxY }.max() ?? 0
        return CGSize(width: right, height: bottom)
    }

    public func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        for (part, place) in zip(subviews, place(subviews, width: bounds.width)) {
            part.place(at: CGPoint(x: bounds.minX + place.minX, y: bounds.minY + place.minY), proposal: .init(place.size))
        }
    }

    private func place(_ parts: Subviews, width: CGFloat) -> [CGRect] {
        var x: CGFloat = 0, y: CGFloat = 0, height: CGFloat = 0
        return parts.map { part in
            let size = part.sizeThatFits(.init(width: min(width, part.sizeThatFits(.unspecified).width), height: nil))
            if x > 0, x + size.width > width {
                (x, y, height) = (0, y + height + gap - 2, 0)
            }
            defer {
                x += size.width + gap
                height = max(height, size.height)
            }
            return CGRect(origin: CGPoint(x: x, y: y), size: size)
        }
    }
}

public struct Columns {
    public enum Width {
        case fixed(CGFloat)
        case share(CGFloat, least: CGFloat)
    }

    public let widths: [CGFloat]
    public let gap: CGFloat

    public init(_ columns: [Width], in width: CGFloat, gap: CGFloat = 12) {
        var widths = [CGFloat](repeating: 0, count: columns.count)
        var left = width - gap * CGFloat(columns.count - 1)
        var open: [(place: Int, share: CGFloat, least: CGFloat)] = []
        for (place, column) in columns.enumerated() {
            switch column {
            case .fixed(let width):
                widths[place] = width
                left -= width
            case .share(let share, let least):
                open.append((place, share, least))
            }
        }
        // Where a share is too small, the column takes its smallest width and the others divide the rest.
        while !open.isEmpty {
            let one = left / open.reduce(0) { $0 + $1.share }
            let small = open.filter { $0.share * one < $0.least }
            for column in small.isEmpty ? open : small {
                widths[column.place] = small.isEmpty ? column.share * one : column.least
                left -= widths[column.place]
            }
            open.removeAll { column in small.isEmpty || small.contains { $0.place == column.place } }
        }
        self.widths = widths
        self.gap = gap
    }
}
