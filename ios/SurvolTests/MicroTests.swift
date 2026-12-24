#if DEBUG
import Testing

@testable import Survol

struct MicroTests {
    @Test func leNiveauSuitLaVoix() {
        func niveau(_ amplitude: Float) -> Double {
            (0..<4096).map { $0.isMultiple(of: 2) ? amplitude : -amplitude }.withUnsafeBufferPointer(Micro.niveau)
        }
        #expect(niveau(0) == 0, "le silence, sans logarithme de zéro")
        #expect(niveau(0.001) == 0, "un souffle, à −60 dB")
        #expect(abs(niveau(0.0316) - 0.5) < 0.01, "une voix, à −30 dB")
        #expect(niveau(1) == 1)
        #expect([Float]().withUnsafeBufferPointer(Micro.niveau) == 0)
    }
}
#endif
