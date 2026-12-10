// Does not compile: the forms a hand-made module cannot mean, `imports: false` (absent says
// it) and a counting report's ignored first word (its count is kept, never written).
import { engineFunctions, handMadeModule } from "../../ts/testing/hand-made.ts";

void handMadeModule({ memory: true, imports: false, functions: engineFunctions() });
void engineFunctions({ engine_replaced: { countingReport: [0, 5, 1, 2] } });
// The control: the forms it means compile.
void handMadeModule({ memory: true, imports: true, functions: engineFunctions({ engine_replaced: { countingReport: [5, 1, 2] } }) });
