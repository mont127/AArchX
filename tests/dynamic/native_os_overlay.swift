// Pins the guest os overlay: OSLog, os_log and os_signpost below are Swift
// overlay symbols that native mode must answer with the x86_64
// /usr/lib/swift/libswiftos.dylib copied into runtime/guest. os_log and
// os_signpost build their message in a pack that _os_log_pack_size sizes,
// _os_log_pack_fill and _os_signpost_pack_fill prepare, and os_log_pack_send
// and _os_signpost_pack_send hand to the native log, so every one of those
// private libSystem functions is crossed.
import os

let log = OSLog(subsystem: "com.aarchx.tests", category: "overlay")
print("error enabled", log.isEnabled(type: .error))
print("fault enabled", log.isEnabled(type: .fault))
print("types", OSLogType.default.rawValue, OSLogType.info.rawValue, OSLogType.debug.rawValue,
      OSLogType.error.rawValue, OSLogType.fault.rawValue)
os_log("plain message")
os_log("number %d and %{public}d", log: log, type: .error, 42, 43)
os_log("double %f", log: .default, type: .fault, 1.5)
os_log("five %d %d %d %d %d", log: log, type: .info, 1, 2, 3, 4, 5)
print("os_log sent")

print("signpost ids", OSSignpostID.exclusive.rawValue, OSSignpostID.invalid.rawValue, OSSignpostID.null.rawValue)
let generated = OSSignpostID(log: log)
print("generated distinct", generated != .invalid, generated != .null)
let object = ManagedBuffer<Int, Int>.create(minimumCapacity: 1) { _ in 0 }
let fromObject = OSSignpostID(log: log, object: object)
print("object id stable", fromObject == OSSignpostID(log: log, object: object))
os_signpost(.begin, log: log, name: "interval", signpostID: generated)
os_signpost(.event, log: log, name: "interval", signpostID: generated, "step %d", 7)
os_signpost(.end, log: log, name: "interval", signpostID: generated, "done %{public}d %f", 8, 0.5)
print("os_signpost sent")

var lock = os_unfair_lock()
os_unfair_lock_lock(&lock)
print("trylock while held", os_unfair_lock_trylock(&lock))
os_unfair_lock_unlock(&lock)
print("os overlay ok")
