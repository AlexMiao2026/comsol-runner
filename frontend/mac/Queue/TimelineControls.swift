import Backend
import Shared
import SwiftUI

struct TimelineControls: View {
    let schedule: Schedule
    let act: Act

    var body: some View {
        HStack(spacing: 8) {
            Button("Compress idle", systemImage: "arrow.down.right.and.arrow.up.left") {
                act(.compressIdle(enabled: !schedule.compressIdle))
            }
            .buttonStyle(PlainButton(picked: schedule.compressIdle))
            .foregroundStyle(schedule.compressIdle ? Palette.text : Palette.dim)
            .accessibilityAddTraits(schedule.compressIdle ? .isSelected : [])
            .help("Shorten idle time to thin bands where no computer was running a job.")
            Button { act(.live) } label: {
                HStack(spacing: 6) {
                    Image(systemName: schedule.live ? "circle.fill" : "circle").font(.system(size: 8))
                    Text("Live").font(.small.weight(.semibold))
                }
                .foregroundStyle(schedule.live ? Palette.ok : Palette.dim)
                .padding(.horizontal, 11).frame(minHeight: 28)
                .background(schedule.live ? Palette.ok.opacity(0.12) : Palette.raised, in: .capsule)
                .contentShape(.capsule)
            }
            .buttonStyle(.plain)
            .disabled(schedule.live)
            .accessibilityLabel(schedule.live ? "Live, following the latest runs" : "Live, return to now")
            .help(schedule.live ? "Following the latest runs" : "Return to now and follow new runs")
        }
    }
}
