import Backend
import Shared
import SwiftUI

/// The frame places these controls beside the page tabs.
public struct TimelineControls: View {
    let schedule: Schedule
    let options: TimelineOptions
    let act: Act

    public init(schedule: Schedule, options: TimelineOptions, act: @escaping (QueueIntent) -> Void) {
        self.schedule = schedule
        self.options = options
        self.act = act
    }

    public var body: some View {
        HStack(spacing: 10) {
            Button("Compress idle", systemImage: "arrow.down.right.and.arrow.up.left") {
                act(.compressIdle(enabled: !schedule.compressIdle))
            }
            .buttonStyle(PlainButton(picked: schedule.compressIdle))
            .foregroundStyle(schedule.compressIdle ? Palette.text : Palette.dim)
            .accessibilityAddTraits(schedule.compressIdle ? .isSelected : [])
            .help("Shorten idle time to thin bands where no computer was running a job.")
            HStack(spacing: 2) {
                Button("Zoom out", systemImage: "minus") { act(.zoom(at: schedule.zoomAt, inward: false)) }
                    .labelStyle(.iconOnly).help("Zoom out").disabled(!schedule.canZoomOut)
                TimelineMenu(options: options, act: act)
                Button("Zoom in", systemImage: "plus") { act(.zoom(at: schedule.zoomAt, inward: true)) }
                    .labelStyle(.iconOnly).help("Zoom in").disabled(!schedule.canZoomIn)
            }
            HStack(spacing: 2) {
                Button("Earlier", systemImage: "arrow.left") { act(.pan(forward: false)) }
                    .labelStyle(.iconOnly).help("Earlier").disabled(!schedule.earlier)
                Button("Later", systemImage: "arrow.right") { act(.pan(forward: true)) }
                    .labelStyle(.iconOnly).help("Later").disabled(!schedule.later)
                Button("Live", systemImage: "circle.fill") { act(.live) }
                    .foregroundStyle(schedule.live ? Palette.ok : Palette.dim)
                    .buttonStyle(PlainButton(picked: schedule.live))
                    .accessibilityAddTraits(schedule.live ? .isSelected : [])
                    .help("Follow the latest run")
            }
        }
        .buttonStyle(PlainButton())
    }
}
