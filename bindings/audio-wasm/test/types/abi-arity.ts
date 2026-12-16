// Does not compile: a name read by a reader of another arity than its parameters'.
import type { NamesOfArity } from "../../ts/abi.ts";

const none: NamesOfArity<0> = "engine_input";
const five: NamesOfArity<5> = "engine_param";
// The control: each name at its own arity.
const one: NamesOfArity<1> = "engine_input";
const change: NamesOfArity<5> = "engine_change";
void [none, five, one, change];
