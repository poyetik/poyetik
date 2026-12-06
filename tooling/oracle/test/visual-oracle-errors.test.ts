import { expect, test, vi } from "vitest";
import type * as VisualInputs from "../src/visual-inputs.ts";
import { judgeVisual } from "../src/visual-oracle.ts";

// A case reader that fails as a bug would: with an error that is not an input error.
vi.mock("../src/visual-inputs.ts", async (original) => ({
  ...(await original<typeof VisualInputs>()),
  parseVisualCase: (): never => {
    throw new RangeError("boom");
  },
}));

test("lets an error of the visual case reader that is not an input error through", () => {
  expect(() =>
    judgeVisual({
      cases: new Map([["square", "{}"]]),
      references: `{\n  "square": "${"0".repeat(64)}"\n}\n`,
      exported: new Set(["square"]),
      withImages: () => {
        throw new Error("never opened");
      },
      casesDir: "vis/cases",
      commands: {
        export: "cargo run -p visual-cli -- export /repo/vis /repo/out",
        bless: "cargo run -p visual-cli -- bless /repo/vis",
        read: (path) => `cargo run -p visual-cli -- read /repo/${path}`,
        restore: (path) => `git checkout HEAD -- /repo/${path}`,
      },
    }),
  ).toThrow(new RangeError("boom"));
});
