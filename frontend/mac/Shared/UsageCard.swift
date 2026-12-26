import Backend
import SwiftUI

public struct UsageCard: View {
    let storage: Storage

    public init(_ storage: Storage) { self.storage = storage }

    public var body: some View {
        VStack(alignment: .leading, spacing: 13) {
            HStack {
                Text("Storage")
                Spacer()
                Text(storage.total)
            }.font(.system(size: 16, weight: .semibold))
            GeometryReader { box in
                HStack(spacing: 0) {
                    ForEach(storage.parts, id: \.label) { part in
                        Palette.hue(part.hue).frame(width: box.size.width * part.fraction)
                    }
                }
            }
            .frame(height: 8).background(Palette.line).clipShape(Capsule())
            LazyVGrid(columns: [GridItem(.adaptive(minimum: 119), alignment: .leading)], spacing: 8) {
                ForEach(storage.parts, id: \.label) { part in
                    HStack(spacing: 5) {
                        Circle().fill(Palette.hue(part.hue)).frame(width: 8, height: 8)
                        Text(part.label).foregroundStyle(Palette.dim)
                        Text(part.size)
                    }.font(.system(size: 12))
                }
            }
        }.padding(16).background(Palette.panel, in: .rect(cornerRadius: Metrics.radius))
    }
}
