// Does not compile: a hand-made function named outside the engine's functions (`FUNCTIONS`),
// misspelt or in another case. The typed API's only, as `hand-made-misspelt.ts` says.
import { PARAMS } from "../../ts/abi.ts";
import type { HandMadeFunction } from "../../ts/testing/hand-made.ts";

export const misspelt: HandMadeFunction = { name: "engine_lod", params: PARAMS.engine_load, body: { i32: 1 } };
export const camel: HandMadeFunction = { name: "engineLoad", params: PARAMS.engine_load, body: { i32: 1 } };
// The control: the engine's own name compiles.
export const control: HandMadeFunction = { name: "engine_load", params: PARAMS.engine_load, body: { i32: 1 } };
