// swift-tools-version: 6.2

import PackageDescription

// Every page is a module of its own and sees only `Shared` and `Backend`, so no page can reach into another.
// build.sh writes `.generated`: the Rust library and its Swift side.
let page: [Target.Dependency] = ["Backend", "Shared"]

let package = Package(
    name: "COMSOLRunner",
    platforms: [.macOS(.v15)],
    targets: [
        .binaryTarget(name: "BackendFFI", path: ".generated/BackendFFI.xcframework"),
        .target(name: "Backend", dependencies: ["BackendFFI"], path: ".generated/Backend"),
        .target(name: "Shared", dependencies: ["Backend"], path: "Shared"),
        .target(name: "Projects", dependencies: page, path: "Projects"),
        .target(name: "Jobs", dependencies: page, path: "Jobs"),
        .target(name: "Queue", dependencies: page, path: "Queue"),
        .target(name: "Files", dependencies: page, path: "Files"),
        .target(name: "Settings", dependencies: page, path: "Settings"),
        .executableTarget(
            name: "COMSOLRunner",
            dependencies: page + ["Queue", "Jobs", "Projects", "Files", "Settings"],
            path: "App",
            exclude: ["Info.plist", "icon.icns"]
        ),
    ],
    swiftLanguageModes: [.v6]
)
