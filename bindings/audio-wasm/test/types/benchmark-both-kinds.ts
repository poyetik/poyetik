// Compiles: a consumer giving each box benchmark its drive, the steady kind none.
import type { BoxBenchmark, Drive } from "../../benchmarks/suite.ts";

export function driveOf(benchmark: BoxBenchmark): Drive | null {
  switch (benchmark.kind) {
    case "steady":
      return null;
    case "driven":
      return benchmark.drive;
  }
}
