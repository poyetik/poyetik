// Does not compile: PARAMS's own clause, given PARAMS without a name of FUNCTIONS, and
// PARAMS with a name outside them.
import { PARAMS, type EngineFunction, type ValueType } from "../../ts/abi.ts";

const { engine_change: removed, ...lacking } = PARAMS;
void removed;
void (lacking satisfies Readonly<Record<EngineFunction, readonly ValueType[]>>);
void ({ ...PARAMS, engine_extra: [] } as const satisfies Readonly<Record<EngineFunction, readonly ValueType[]>>);
// The control: PARAMS itself satisfies it.
void (PARAMS satisfies Readonly<Record<EngineFunction, readonly ValueType[]>>);
