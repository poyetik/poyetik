import { beforeEach, describe, expect, test } from "vitest";
import { readFileSync } from "node:fs";
import { BUFFER, BYTES, DISPLAY_BINDINGS, PARAMS_FIELDS, PLACEMENT_FIELDS, SQUARE_BINDINGS, WORKGROUPS, displayParams, uniformInto, type Ending, type GpuDrawing, type GpuSetup, type GpuSource, ROW_ALIGNMENT, type Refusal, TEXTURE_COPY_DST, gpuSquare } from "../src/gpu-square.ts";
import { FakeCanvas, FakeDevice, fakeGpu, gpuLog, leaked, openDevices, watchFailures } from "./gpu-fakes.ts";
import { findUp } from "./repository.ts";

/** A page module for the GPU: placements counting from the index, two one-line shaders, thresholds 0 to 509. */
const SOURCE: GpuSource = {
  placement: (index) => [Number(index), Number(index) + 1, 2, 3],
  shader: (kind) => `${kind} shader`,
  thresholds: () => Uint32Array.from({ length: 510 }, (_slot, at) => at),
};

/** 320 × 180: rows of 1280 bytes, five times the alignment of a copy. */
const SIZE = { width: 320, height: 180 } as const;

/** The drawing `setup` gives; throws, with the reason, when the GPU refused it. */
function drawn(setup: GpuSetup): GpuDrawing {
  if (setup.kind === "refused") {
    throw new Error(`refused: ${setup.why.reason}`);
  }
  return setup;
}

/** Why `setup` was refused; throws when it gives a drawing. */
function why(setup: GpuSetup): Refusal {
  if (setup.kind === "drawing") {
    throw new Error("a drawing, not a refusal");
  }
  return setup.why;
}

/** Ignores an ending: for the tests that never see one. */
const NO_ENDING = (): void => undefined;

/** Lets the device's promises settle (its loss), as the browser's event loop would. */
async function settled(): Promise<void> {
  for (let turn = 0; turn < 4; turn += 1) {
    await Promise.resolve();
  }
}

beforeEach(() => {
  gpuLog.length = 0;
});

describe("gpuSquare", () => {
  test("sets the library's shaders up on the GPU, then draws each image in two passes and one copy to the canvas", async () => {
    const device = new FakeDevice("device");
    const canvas = new FakeCanvas();
    const draw = drawn(await gpuSquare(fakeGpu(device), () => canvas, SOURCE, SIZE, NO_ENDING));
    const pixels = 320 * 180;
    expect(gpuLog).toStrictEqual([
      "adapter",
      "device",
      "listen uncapturederror",
      "push validation",
      "push out-of-memory",
      "push internal",
      "module of square shader",
      "pipeline of module square shader at main, layout auto",
      "module of display shader",
      "pipeline of module display shader at main, layout auto",
      `buffer 1: 32 bytes, usage ${String(BUFFER.UNIFORM | BUFFER.COPY_DST)}`,
      `buffer 2: ${String(pixels * 16)} bytes, usage ${String(BUFFER.STORAGE)}`,
      `buffer 3: 2040 bytes, usage ${String(BUFFER.STORAGE | BUFFER.COPY_DST)}`,
      `buffer 4: 16 bytes, usage ${String(BUFFER.UNIFORM | BUFFER.COPY_DST)}`,
      `buffer 5: ${String(pixels * 4)} bytes, usage ${String(BUFFER.STORAGE | BUFFER.COPY_SRC)}`,
      "write buffer 3 at 0: 510 words from 0",
      // 57 600 pixels, 900 workgroups of 64 in one row.
      "write buffer 4 at 0: [57600, 57600, 0, 0]",
      "group of pipeline module square shader layout 0: 0 buffer 1, 1 buffer 2",
      "group of pipeline module display shader layout 0: 0 buffer 4, 1 buffer 2, 2 buffer 3, 3 buffer 5",
      "pop internal",
      "pop out-of-memory",
      "pop validation",
      `configure device, rgba8unorm, opaque, usage ${String(TEXTURE_COPY_DST)}`,
    ]);
    gpuLog.length = 0;
    draw.draw(7n);
    draw.draw(8n);
    const image = (index: number, texture: number): string[] => [
      `write buffer 1 at 0: [${String(index)}, ${String(index + 1)}, 2, 3, 320, 0, 180, 0]`,
      "encoder",
      "  pass",
      "  pipeline pipeline module square shader",
      "  group 0 group of pipeline module square shader layout 0",
      // 40 × 23 workgroups of 8 × 8 cover 320 × 180.
      "  dispatch 40 x 23",
      "  end",
      "  pass",
      "  pipeline pipeline module display shader",
      "  group 0 group of pipeline module display shader layout 0",
      "  dispatch 900 x 1",
      "  end",
      `  copy buffer 5, rows of 1280 bytes, to texture ${String(texture)}, 320 x 180`,
      "submit commands",
    ];
    expect(gpuLog).toStrictEqual([...image(7, 1), ...image(8, 2)]);
    expect([BUFFER, TEXTURE_COPY_DST, ROW_ALIGNMENT]).toStrictEqual([{ MAP_READ: 1, COPY_SRC: 4, COPY_DST: 8, UNIFORM: 64, STORAGE: 128 }, 2, 256]);
    draw.release();
  });

  test("covers an image whose sides are not multiples of a workgroup's", async () => {
    const draw = drawn(await gpuSquare(fakeGpu(new FakeDevice("device")), () => new FakeCanvas(), SOURCE, { width: 64, height: 9 }, NO_ENDING));
    expect(gpuLog).toContain("write buffer 4 at 0: [576, 576, 0, 0]");
    gpuLog.length = 0;
    draw.draw(0n);
    expect(gpuLog.filter((line) => line.startsWith("  dispatch"))).toStrictEqual(["  dispatch 8 x 2", "  dispatch 9 x 1"]);
    draw.release();
  });

  test("says there is no GPU to give, without asking for more than it needs, the device destroyed", async () => {
    const canvas = new FakeCanvas();
    const cases: readonly (readonly [string, () => Promise<GpuSetup>, readonly string[]])[] = [
      ["this browser has no WebGPU", () => gpuSquare(undefined, () => canvas, SOURCE, SIZE, NO_ENDING), []],
      ["no adapter", () => gpuSquare(fakeGpu(null), () => canvas, SOURCE, SIZE, NO_ENDING), ["adapter"]],
      ["the adapter request was rejected: Error: no adapter for this page", () => gpuSquare(fakeGpu(new FakeDevice("device"), undefined, true), () => canvas, SOURCE, SIZE, NO_ENDING), ["adapter"]],
      ["the canvas refused a WebGPU context", () => gpuSquare(fakeGpu(new FakeDevice("device")), () => null, SOURCE, SIZE, NO_ENDING), ["adapter", "device", "destroy device"]],
      ["the page no longer shows the square", () => gpuSquare(fakeGpu(new FakeDevice("device")), () => canvas, SOURCE, SIZE, NO_ENDING, () => false), ["adapter", "device", "destroy device"]],
    ];
    for (const [reason, setup, asked] of cases) {
      gpuLog.length = 0;
      expect(why(await setup()), reason).toStrictEqual({ kind: "absent", reason });
      expect(gpuLog.filter((line) => ["adapter", "device", "destroy device", "configure"].some((start) => line.startsWith(start))), `${reason}: what was asked`).toStrictEqual(asked);
    }
  });

  test("gives the canvas to the CPU, the device destroyed, whenever the GPU's setup fails, and says why", async () => {
    /** A device broken by `breaking`. */
    const broken = (breaking: (device: FakeDevice) => void): FakeDevice => {
      const device = new FakeDevice("device");
      breaking(device);
      return device;
    };
    const cases: readonly (readonly [Refusal, FakeDevice, boolean])[] = [
      [{ kind: "defect", reason: "a pipeline was refused: Error: the shader does not compile" }, broken((device) => Object.assign(device, { rejectPipelines: true })), true],
      [{ kind: "defect", reason: "the validation error scope caught: a binding of the wrong size" }, broken((device) => device.refusals.set("validation", "a binding of the wrong size")), true],
      [{ kind: "environment", reason: "the out-of-memory error scope caught: no room" }, broken((device) => device.refusals.set("out-of-memory", "no room")), true],
      [{ kind: "defect", reason: "the internal error scope caught: no reason given" }, broken((device) => device.refusals.set("internal", "")), true],
      // Scopes popped innermost first: the internal error is the one said.
      [{ kind: "defect", reason: "the internal error scope caught: the driver failed" }, broken((device) => device.refusals.set("out-of-memory", "no room").set("internal", "the driver failed")), true],
      [{ kind: "environment", reason: "900 workgroups in a dispatch, more than the device's 899" }, broken((device) => Object.assign(device, { limits: { ...device.limits, maxComputeWorkgroupsPerDimension: 899 } })), false],
      [{ kind: "environment", reason: `a binding of ${String(320 * 180 * 16)} bytes, more than the device's ${String(320 * 180 * 16 - 1)}` }, broken((device) => Object.assign(device, { limits: { ...device.limits, maxStorageBufferBindingSize: 320 * 180 * 16 - 1 } })), false],
      [{ kind: "environment", reason: "the device was lost while it was set up: no reason given" }, broken((device) => { device.lose(""); }), true],
      [{ kind: "environment", reason: "the device was lost while it was set up: the GPU process crashed" }, broken((device) => { device.lose("the GPU process crashed"); }), true],
      // Lost while its pipelines compile, the loss settling just after their refusal: an environment, never a defect.
      [{ kind: "environment", reason: "the device was lost while it was set up: lost compiling" }, broken((device) => Object.assign(device, { losesCompiling: "lost compiling" })), true],
    ];
    for (const [refusal, device, scoped] of cases) {
      gpuLog.length = 0;
      const endings: Ending[] = [];
      expect(why(await gpuSquare(fakeGpu(device), () => new FakeCanvas(), SOURCE, SIZE, (ending) => endings.push(ending))), refusal.reason).toStrictEqual(refusal);
      expect(gpuLog.at(-1), refusal.reason).toBe("destroy device");
      expect(gpuLog.some((line) => line.startsWith("configure")), `${refusal.reason}: the canvas left free`).toBe(false);
      expect(gpuLog.includes("push validation"), `${refusal.reason}: within scopes, or refused before`).toBe(scoped);
      device.raise("after the refusal");
      await settled();
      expect(endings, `${refusal.reason}: never an ending, it never drew`).toStrictEqual([]);
    }
    // Rows a copy cannot take: the size is the page's own choice, a defect, refused before any request.
    gpuLog.length = 0;
    expect(why(await gpuSquare(fakeGpu(new FakeDevice("device")), () => new FakeCanvas(), SOURCE, { width: 100, height: 9 }, NO_ENDING))).toStrictEqual({ kind: "defect", reason: "rows of 400 bytes, not a multiple of the 256 a copy to a canvas takes" });
    expect(gpuLog, "nothing asked").toStrictEqual([]);
    gpuLog.length = 0;
    expect(why(await gpuSquare(fakeGpu(new FakeDevice("device"), new Error("refused")), () => new FakeCanvas(), SOURCE, SIZE, NO_ENDING))).toStrictEqual({ kind: "environment", reason: "the device was refused: Error: refused" });
    expect(gpuLog, "nothing to destroy").toStrictEqual(["adapter", "device"]);
    const exact = new FakeDevice("device");
    exact.limits = { maxComputeWorkgroupsPerDimension: 900, maxStorageBufferBindingSize: 320 * 180 * 16 };
    drawn(await gpuSquare(fakeGpu(exact), () => new FakeCanvas(), SOURCE, SIZE, NO_ENDING)).release();
  });

  test("destroys the device and throws on what the page module throws", async () => {
    const trap = new Error("the visual module trapped and cannot be used again");
    for (const [what, source] of [
      ["a shader", { ...SOURCE, shader: () => { throw trap; } }],
      ["the thresholds", { ...SOURCE, thresholds: () => { throw trap; } }],
    ] as const satisfies readonly (readonly [string, GpuSource])[]) {
      gpuLog.length = 0;
      await expect(gpuSquare(fakeGpu(new FakeDevice("device")), () => new FakeCanvas(), source, SIZE, NO_ENDING), what).rejects.toBe(trap);
      expect(gpuLog.at(-1), what).toBe("destroy device");
    }
  });

  test("ends the drawing once, failed, when the GPU raises an error while it draws", async () => {
    for (const [message, reason] of [["a texture of the wrong size", "a texture of the wrong size"], ["", "no reason given"]] as const) {
      const device = new FakeDevice("device");
      const endings: Ending[] = [];
      const drawing = drawn(await gpuSquare(fakeGpu(device), () => new FakeCanvas(), SOURCE, SIZE, (ending) => endings.push(ending)));
      device.raise(message);
      device.raise("a second error");
      device.lose("lost after");
      await settled();
      expect(endings, message).toStrictEqual([{ kind: "failed", reason }]);
      drawing.release();
    }
  });

  test("ends the drawing once, lost, with the reason the GPU gave or its absence", async () => {
    for (const [message, reason] of [["the GPU process crashed", "the GPU process crashed"], ["", "no reason given"]] as const) {
      const device = new FakeDevice("device");
      const endings: Ending[] = [];
      const drawing = drawn(await gpuSquare(fakeGpu(device), () => new FakeCanvas(), SOURCE, SIZE, (ending) => endings.push(ending)));
      device.lose(message);
      await settled();
      device.raise("an error after the loss");
      expect(endings, message).toStrictEqual([{ kind: "lost", reason }]);
      drawing.release();
    }
  });

  test("never reports the end of a drawing the page released itself", async () => {
    const device = new FakeDevice("device");
    const endings: Ending[] = [];
    const drawing = drawn(await gpuSquare(fakeGpu(device), () => new FakeCanvas(), SOURCE, SIZE, (ending) => endings.push(ending)));
    gpuLog.length = 0;
    drawing.release();
    expect(gpuLog).toStrictEqual(["destroy device"]);
    // A browser loses a device it destroys.
    device.lose("destroyed");
    device.raise("an error after the release");
    await settled();
    expect(endings).toStrictEqual([]);
  });
});

test("the leak law names every device handed to the page and left open, once", async () => {
  // What the law catches: a device the page received and never destroyed, as a setup that
  // threw left one before the page module's throws were caught.
  const open = new FakeDevice("left open");
  const closed = new FakeDevice("closed");
  for (const device of [open, closed]) {
    await (await fakeGpu(device).requestAdapter())?.requestDevice();
  }
  closed.destroy();
  expect(leaked()).toStrictEqual(["left open"]);
  expect(leaked(), "forgotten once named").toStrictEqual([]);
});

test("the leak law at every failure names the devices a square that says it failed still holds", async () => {
  // What the law catches: a square that failed while drawing on the GPU and kept its device,
  // its later loss then heard (third deep review of visual block 2).
  // A section of its own, outside the page every test's own law watches.
  const root = document.createElement("section");
  // The square's failure region, holding `said` as a paragraph when it says something.
  const failure = (said?: string): void => {
    const region = document.createElement("div");
    region.setAttribute("data-testid", "square-failure");
    if (said !== undefined) {
      const paragraph = document.createElement("p");
      paragraph.textContent = said;
      region.append(paragraph);
    }
    root.replaceChildren(region);
  };
  const watched = watchFailures(root, openDevices);
  try {
    const device = new FakeDevice("held");
    await (await fakeGpu(device).requestAdapter())?.requestDevice();
    failure();
    await Promise.resolve();
    expect(watched.held(), "no failure said, nothing kept").toStrictEqual([]);
    failure("The square cannot be shown.");
    await Promise.resolve();
    expect(watched.held(), "said while the device is open").toStrictEqual([["held"]]);
    expect(watched.held(), "forgotten once named").toStrictEqual([]);
    device.destroy();
    failure("The square cannot be shown again.");
    await Promise.resolve();
    expect(watched.held(), "said once the device is destroyed").toStrictEqual([]);
  } finally {
    watched.disconnect();
    expect(leaked()).toStrictEqual([]);
  }
});

/**
 * The fields of `struct <name>` in `source`, in order: every line of its body a field
 * `name: u32` (the last one's comma optional), a comment or blank; or the first line that is
 * none of these, which the page's uniform could not follow (another type, two fields on a line).
 */
function uniformFields(source: string, name: string): { readonly fields: readonly string[] } | { readonly refused: string } {
  const body = new RegExp(`struct ${name} \\{([^}]*)\\}`, "u").exec(source)?.[1];
  if (body === undefined) {
    return { refused: `no struct ${name}` };
  }
  const fields: string[] = [];
  for (const line of body.split("\n").map((each) => each.trim())) {
    if (line === "" || line.startsWith("//")) {
      continue;
    }
    const field = /^(\w+): u32,?$/u.exec(line)?.[1];
    if (field === undefined) {
      return { refused: line };
    }
    fields.push(field);
  }
  return { fields };
}

/** What the page must know of a shader, read from its WGSL source: its workgroup size, its uniform's fields in order (each a 32-bit integer) and the names of its bindings of group 0, in order. */
function shaderLayout(path: string, uniform: string): { readonly workgroup: readonly number[]; readonly fields: ReturnType<typeof uniformFields>; readonly bindings: readonly string[] } {
  const source = readFileSync(findUp(path), "utf8");
  const workgroup = /@workgroup_size\(([^)]*)\)/u.exec(source)?.[1]?.split(",").map((side) => Number(side.trim())) ?? [];
  const bindings = [...source.matchAll(/@group\(0\) @binding\((\d+)\) var(?:<[^>]*>)? (\w+):/gu)].map(([, binding, name]) => [Number(binding), name ?? ""] as const);
  expect(bindings.map(([binding]) => binding), `${path}: bindings in order`).toStrictEqual(bindings.map((_binding, at) => at));
  return { workgroup, fields: uniformFields(source, uniform), bindings: bindings.map(([, name]) => name) };
}

test("holds the page's workgroups, uniforms and bindings to the library's WGSL", () => {
  // The page dispatches, binds and writes its uniforms by its own constants: a shader whose
  // workgroup, uniform or bindings changed without them would be dispatched, bound or fed wrong.
  const square = shaderLayout("crates/visual-boxes/src/square.wgsl", "Placement");
  const display = shaderLayout("crates/visual-core/src/display.wgsl", "Params");
  expect([square, display]).toStrictEqual([
    { workgroup: [WORKGROUPS.square, WORKGROUPS.square], fields: { fields: [...PLACEMENT_FIELDS] }, bindings: [...SQUARE_BINDINGS] },
    { workgroup: [WORKGROUPS.display], fields: { fields: [...PARAMS_FIELDS] }, bindings: [...DISPLAY_BINDINGS] },
  ]);
  // Each uniform's bytes derived from its fields, padded to 16 bytes.
  expect([BYTES.placement, BYTES.params]).toStrictEqual([32, 16]);
  // The display uniform: the pixels, the pixels of one row of workgroups, padding.
  expect([...displayParams(130)]).toStrictEqual([130, 3 * WORKGROUPS.display, 0, 0]);
  expect(displayParams(130).byteLength).toBe(BYTES.params);
});

test("writes a uniform by its fields' names, in their order, the padding zero", () => {
  const words = Uint32Array.of(9, 9, 9, 9, 9, 9, 9, 9);
  expect([...uniformInto(words, PLACEMENT_FIELDS, { left: 1, right: 2, top: 3, bottom: 4, width: 5, first_row: 6, rows: 7 })]).toStrictEqual([1, 2, 3, 4, 5, 6, 7, 0]);
  expect([...uniformInto(words, ["b", "a"], { a: 1, b: 2 })], "by name, in the fields' order").toStrictEqual([2, 1, 0, 0, 0, 0, 0, 0]);
});

test("reads a uniform's fields from the WGSL by name, refusing any line it cannot read (third deep review of visual block 2)", () => {
  /** A shader with a uniform of `body`. */
  const shader = (body: string): string => `struct Params {\n${body}\n}\n@group(0) @binding(0) var<uniform> params: Params;`;
  expect(uniformFields(shader("    // The pixels.\n    count: u32,\n\n    stride: u32,"), "Params")).toStrictEqual({ fields: ["count", "stride"] });
  // What the old reader, which counted the lines `name: u32,`, accepted: two swapped fields
  // (the same count), a signed field (left out of the count) and a last field without its comma.
  expect(uniformFields(shader("    stride: u32,\n    count: u32,"), "Params"), "swapped: the names in their order, which the page's differ from").toStrictEqual({ fields: ["stride", "count"] });
  expect(uniformFields(shader("    count: u32,\n    stride: i32,"), "Params"), "a field of another type").toStrictEqual({ refused: "stride: i32," });
  expect(uniformFields(shader("    count: u32,\n    stride: u32,\n    padding: u32"), "Params"), "a last field without its comma, counted").toStrictEqual({ fields: ["count", "stride", "padding"] });
  expect(uniformFields(shader("    count: u32, stride: u32,"), "Params"), "two fields on a line").toStrictEqual({ refused: "count: u32, stride: u32," });
  expect(uniformFields(shader("    count: u32,"), "Placement")).toStrictEqual({ refused: "no struct Placement" });
});
