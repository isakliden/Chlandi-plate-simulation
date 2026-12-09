import Foundation
import os

final class AudioRingBuffer: @unchecked Sendable {
    private struct RingStorage: Sendable {
        var buffer: [Float]
        var readIdx: Int = 0
        var writeIdx: Int = 0
        var count: Int = 0
        let capacity: Int

        init(capacity: Int) {
            self.capacity = max(capacity, 1024)
            self.buffer = [Float](repeating: 0.0, count: self.capacity)
        }
    }

    private let lock: OSAllocatedUnfairLock<RingStorage>

    init(capacity: Int = 32_768) {
        self.lock = OSAllocatedUnfairLock(initialState: RingStorage(capacity: capacity))
    }

    func clear() {
        lock.withLock { state in
            state.readIdx = 0
            state.writeIdx = 0
            state.count = 0
        }
    }

    func push(sample: Float) {
        lock.withLock { state in
            if state.count == state.capacity {
                state.readIdx = (state.readIdx + 1) % state.capacity
                state.count -= 1
            }
            state.buffer[state.writeIdx] = sample
            state.writeIdx = (state.writeIdx + 1) % state.capacity
            state.count += 1
        }
    }

    func push(samples: UnsafeBufferPointer<Float>) {
        guard !samples.isEmpty else { return }
        lock.withLockUnchecked { state in
            for sample in samples {
                if state.count == state.capacity {
                    state.readIdx = (state.readIdx + 1) % state.capacity
                    state.count -= 1
                }
                state.buffer[state.writeIdx] = sample
                state.writeIdx = (state.writeIdx + 1) % state.capacity
                state.count += 1
            }
        }
    }

    func drain(into output: inout [Float], maxCount: Int) {
        guard maxCount > 0 else { return }
        lock.withLockUnchecked { state in
            let toRead = min(state.count, maxCount)
            guard toRead > 0 else { return }
            let firstChunk = min(toRead, state.capacity - state.readIdx)
            output.append(contentsOf: state.buffer[state.readIdx..<(state.readIdx + firstChunk)])
            let remaining = toRead - firstChunk
            if remaining > 0 {
                output.append(contentsOf: state.buffer[0..<remaining])
            }
            state.readIdx = (state.readIdx + toRead) % state.capacity
            state.count -= toRead
        }
    }
}
