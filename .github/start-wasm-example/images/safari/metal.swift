// Prints what Metal says about the GPU. WebKit gives no WebGPU adapter if it belongs to none of the
// families that it knows, which are Apple 4 to 7 and Mac 2.

import Metal

let families: [(String, MTLGPUFamily)] = [
  ("Apple 4", .apple4),
  ("Apple 5", .apple5),
  ("Apple 6", .apple6),
  ("Apple 7", .apple7),
  ("Mac 2", .mac2),
  ("Metal 3", .metal3),
]

if let device = MTLCreateSystemDefaultDevice() {
  let supported = families.filter { device.supportsFamily($0.1) }.map { $0.0 }
  print("\(device.name), families: \(supported.joined(separator: ", "))")
} else {
  print("no Metal device")
}
