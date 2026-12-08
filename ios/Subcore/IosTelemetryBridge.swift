import UIKit

enum IosTelemetryBridge {
    static func currentBatteryPct() -> Double? {
        UIDevice.current.isBatteryMonitoringEnabled = true
        let level = UIDevice.current.batteryLevel
        guard level >= 0 else { return nil }
        return Double(round(level * 100))
    }

    static func isCharging() -> Bool {
        UIDevice.current.isBatteryMonitoringEnabled = true
        let state = UIDevice.current.batteryState
        return state == .charging || state == .full
    }

    static func enrich(_ payload: IosSignalPayload) -> IosSignalPayload {
        var copy = payload
        if copy.batteryPct == nil {
            copy.batteryPct = currentBatteryPct()
        }
        if copy.isCharging == nil {
            copy.isCharging = isCharging()
        }
        return copy
    }
}
