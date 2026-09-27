import { OpId } from "./OpId";
import type { OpIdRange } from "./treeTypes";
import type { NodeOperation } from "./operations";

/**
 * Helper function to subtract one set of ranges from another.
 * Returns the ranges in A that are not in B.
 * Assumes ranges in both A and B are sorted and non-overlapping.
 */
export function subtractRanges(rangesA: number[][], rangesB: number[][]): number[][] {
  if (rangesB.length === 0) return rangesA.map(r => [...r]); // Return a copy
  if (rangesA.length === 0) return []; // If A is empty, nothing to subtract

  const result: number[][] = [];
  let indexB = 0;

  for (const rangeA of rangesA) {
    let currentStart = rangeA[0];
    const endA = rangeA[1];

    // Iterate through ranges in B that could potentially overlap with rangeA
    while (indexB < rangesB.length && rangesB[indexB][1] < currentStart) {
      // Skip ranges in B that are entirely before the current start
      indexB++;
    }

    while (indexB < rangesB.length && rangesB[indexB][0] <= endA) {
      const startB = rangesB[indexB][0];
      const endB = rangesB[indexB][1];

      // If there's a gap before this range in B starts
      if (currentStart < startB) {
        // Add the portion of rangeA before the overlap
        result.push([currentStart, Math.min(endA, startB - 1)]);
      }

      // Move current start past this range in B
      currentStart = Math.max(currentStart, endB + 1);

      // If we've gone past the end of rangeA, break inner loop
      if (currentStart > endA) break;

      // If the current rangeB ends after rangeA, we don't need to check further ranges in B for this rangeA
      if (endB >= endA) break;

      // Only advance indexB if the current rangeB is fully processed relative to currentStart
      if (endB < currentStart) {
        indexB++;
      } else if (startB >= currentStart) {
        indexB++;
      }
    }

    // If there's a remaining part of rangeA after processing overlaps with B
    if (currentStart <= endA) {
      result.push([currentStart, endA]);
    }
  }

  return result;
}

/** Index of the first range whose start is greater than `counter`, by binary search. */
function firstRangeStartingAfter(ranges: number[][], counter: number): number {
  let lo = 0;
  let hi = ranges.length;
  while (lo < hi) {
    const mid = (lo + hi) >>> 1;
    if (ranges[mid][0] <= counter) lo = mid + 1;
    else hi = mid;
  }
  return lo;
}

/**
 * StateVector tracks operations that have been applied using a range-based representation.
 * It's used for synchronization between peers to determine which operations need to be sent.
 */
export class StateVector {
  private ranges: Record<string, number[][]> = {};

  /**
   * Creates a new StateVector.
   * @param initialState Optional initial state to copy from
   */
  constructor(initialState: Record<string, number[][]> = {}) {
    // Create a deep copy of the initial state
    for (const [peerId, peerRanges] of Object.entries(initialState)) {
      this.ranges[peerId] = peerRanges.map(range => [...range]);
    }
  }

  /**
   * Adds one counter for a peer. Ranges stay sorted, disjoint and merged, and the
   * position is found by binary search: property vectors can hold thousands of ranges.
   *
   * @param peerId The peer ID of the operation
   * @param counter The counter value of the operation
   */
  update(peerId: string, counter: number): void {
    const ranges = (this.ranges[peerId] ??= []);
    const next = firstRangeStartingAfter(ranges, counter);
    const prev = next - 1;

    if (prev >= 0 && counter <= ranges[prev][1]) return;

    const joinsPrev = prev >= 0 && ranges[prev][1] + 1 === counter;
    const joinsNext = next < ranges.length && ranges[next][0] === counter + 1;
    if (joinsPrev && joinsNext) {
      ranges[prev][1] = ranges[next][1];
      ranges.splice(next, 1);
    } else if (joinsPrev) {
      ranges[prev][1] = counter;
    } else if (joinsNext) {
      ranges[next][0] = counter;
    } else {
      ranges.splice(next, 0, [counter, counter]);
    }
  }

  /**
   * Updates the state vector with a newly applied operation.
   *
   * @param op The operation that was just applied
   */
  updateFromOp(op: NodeOperation): void {
    this.update(op.id.peerId, op.id.counter);
  }

  /**
   * Removes a single operation ID from the state vector.
   *
   * @param peerId The peer ID of the operation
   * @param counter The counter value of the operation
   * @returns true if a counter was removed, false if it was absent
   */
  remove(peerId: string, counter: number): boolean {
    const ranges = this.ranges[peerId];
    if (!ranges) return false;

    const i = firstRangeStartingAfter(ranges, counter) - 1;
    if (i < 0 || counter > ranges[i][1]) return false;

    const [start, end] = ranges[i];
    if (start === end) {
      ranges.splice(i, 1);
    } else if (counter === start) {
      ranges[i][0] = start + 1;
    } else if (counter === end) {
      ranges[i][1] = end - 1;
    } else {
      ranges.splice(i, 1, [start, counter - 1], [counter + 1, end]);
    }

    if (ranges.length === 0) {
      delete this.ranges[peerId];
    }
    return true;
  }

  /**
   * Removes the operation ID from the state vector.
   *
   * @param op The operation to remove
   * @returns true if the operation ID was removed, false if it was absent
   */
  removeFromOp(op: NodeOperation): boolean {
    return this.remove(op.id.peerId, op.id.counter);
  }

  /**
   * Returns the current state vector.
   * Returns a deep copy so callers cannot mutate internal state.
   */
  getState(): Readonly<Record<string, number[][]>> {
    const state: Record<string, number[][]> = {};
    for (const [peerId, peerRanges] of Object.entries(this.ranges)) {
      state[peerId] = peerRanges.map(range => [...range]);
    }
    return state;
  }

  /**
   * Calculates which operation ranges we have that the other state vector is missing
   * by comparing state vectors.
   *
   * @param other The other state vector to compare against
   * @returns Array of operation ID ranges that we have but they don't
   */
  diff(other: StateVector): OpIdRange[] {
    const missingRanges: OpIdRange[] = [];

    // Check what we have that they don't have
    for (const [peerId, ourRanges] of Object.entries(this.ranges)) {
      const theirRanges = other.ranges[peerId] || [];

      // Calculate ranges we have that they don't
      const missing = subtractRanges(ourRanges, theirRanges);

      // Convert to OpIdRange format
      for (const [start, end] of missing) {
        // Ensure the range is valid (start <= end)
        if (start <= end) {
          missingRanges.push({
            peerId,
            start,
            end
          });
        }
      }
    }

    return missingRanges;
  }

  /**
   * Checks if the state vector contains the given operation ID
   *
   * @param opId The operation ID to check
   * @returns true if the operation is in the state vector, false otherwise
   */
  contains(opId: OpId): boolean {
    const ranges = this.ranges[opId.peerId];
    if (!ranges) return false;
    const i = firstRangeStartingAfter(ranges, opId.counter) - 1;
    return i >= 0 && opId.counter <= ranges[i][1];
  }

  /**
   * Creates a copy of this state vector
   */
  clone(): StateVector {
    return new StateVector(this.ranges);
  }

  /**
   * Builds a state vector from an array of operations
   * @param operations The operations to build the state vector from
   * @returns A new StateVector instance
   */
  static fromOperations(operations: ReadonlyArray<NodeOperation>): StateVector {
    const stateVector = new StateVector();
    for (const op of operations) {
      stateVector.updateFromOp(op);
    }
    return stateVector;
  }
}
