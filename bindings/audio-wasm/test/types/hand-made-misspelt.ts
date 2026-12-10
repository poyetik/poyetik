// Does not compile: a body named for a function the engine does not export, alone (the body
// would override nothing) and beside a right name. The typed API's only: a map first held in
// a variable of a wider type escapes the excess-property check, and the encoder refuses only
// a name exported twice (`hand-made.test.ts`).
import { engineFunctions } from "../../ts/testing/hand-made.ts";

void engineFunctions({ engine_replacd: { i32: 0 } });
void engineFunctions({ engine_replaced: { i32: 0 }, engine_proces: "counting" });
// The control: a right name compiles.
void engineFunctions({ engine_replaced: { i32: 0 } });
