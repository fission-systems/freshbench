// swift-tools-version:5.9
// The image check of image-swift.yml (build/m2_swift.py smoke): one tiny Swift program with a C
// target, built by the image's swift_build in every configuration of m2-swift. It is never run.
import PackageDescription

let package = Package(
    name: "m2_smoke",
    products: [.executable(name: "m2_smoke", targets: ["m2_smoke"])],
    targets: [
        .target(name: "CSmoke"),
        .executableTarget(name: "m2_smoke", dependencies: ["CSmoke"]),
    ]
)
