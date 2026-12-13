// Does not compile: a consumer giving each box benchmark its drive must handle the driven
// kind too, or its function lacks a return for it.
import type { BoxBenchmark, Drive } from "../../benchmarks/suite.ts";

export function driveOf(benchmark: BoxBenchmark): Drive | null {
  switch (benchmark.kind) {
    case "steady":
      return null;
  }
}
