import { parseArgs } from "node:util";
import { firstUnsafe, oneLine, shellWord } from "@poyetik/config/one-line";
import {
  ArgumentError,
  addCard,
  addStep,
  BLOCK_END,
  blockGaps,
  formatGap,
  cardBlocks,
  blockLabel,
  parseBlock,
  setStepBlock,
  completeStep,
  BoardError,
  COLUMNS,
  editCard,
  formatId,
  isColumnId,
  moveCard,
  parseBoardBytes,
  parseId,
  parseStepNumber,
  removeCard,
  removeStep,
  renameStep,
  reopenStep,
  serializeBoard,
  setTitle,
  withStatus,
  findCard,
  type Board,
  type Card,
  type ColumnId,
  type EditInput,
} from "../lib/board.ts";

/** Injected I/O: the CLI never touches the disk or the clock directly. */
export interface Io {
  /** The board file, as named in messages. */
  readonly file: string;
  /** The bytes of the board file; throws the system's error (its `code`) when it cannot be read, which `load` names. */
  readonly read: () => Uint8Array;
  /** Replaces the board file with `text`; throws a `BoardError` naming it when it cannot be written. */
  readonly write: (text: string) => void;
  /** Prints one line on stdout: a listing, a card, a confirmation or the help. */
  readonly out: (line: string) => void;
  /** Prints one line on stderr: an `error:` line, the only thing the CLI writes there. */
  readonly err: (line: string) => void;
  /** Today's date, `YYYY-MM-DD`, in the local time zone: stamped on the cards a command changes. */
  readonly today: () => string;
}

/** Thrown when the command line is not a valid command: exit code 2. */
export class UsageError extends Error {
  /**
   * Describes what is wrong with the command line.
   * @param message What is wrong.
   */
  constructor(message: string) {
    super(message);
    this.name = "UsageError";
  }
}

/** The options `parseArgs` reads; each command accepts only some of them (see `COMMAND_OPTIONS`). */
const OPTIONS = {
  column: { type: "string" },
  desc: { type: "string" },
  milestone: { type: "string" },
  position: { type: "string" },
  title: { type: "string" },
} as const;

/** The name of an option, without its `--`. */
type OptionName = keyof typeof OPTIONS;

/**
 * The commands but `step`, in the order the help lists them: the source of the list of
 * commands ({@link Command}), so that a command cannot exist without being in the help, and
 * every table keyed by command is a record over it, which does not compile without each.
 */
const HELP_ORDER = ["list", "show", "add", "move", "edit", "rm", "title", "validate", "help"] as const;

/** A command name: one of {@link HELP_ORDER}, or `step`, which the help lists by its actions. */
type Command = (typeof HELP_ORDER)[number] | "step";

/** The options each command accepts, one entry per command. Any other option is a usage error, never silently ignored. */
const COMMAND_OPTIONS = {
  help: [],
  list: ["column"],
  show: [],
  add: ["desc", "column", "milestone"],
  move: ["position"],
  edit: ["title", "desc", "milestone"],
  rm: [],
  title: [],
  step: [],
  validate: [],
} as const satisfies Record<Command, readonly OptionName[]>;

/** What follows each option's name in the usage, the value it takes. */
const OPTION_VALUES = {
  column: "<col>",
  desc: "<t>",
  milestone: "<m>",
  position: "<n>",
  title: "<t>",
} as const satisfies Record<OptionName, string>;

/**
 * The command and its arguments, then what it does, of each command but `step`. The options are added from `COMMAND_OPTIONS` ({@link commandUsage}),
 * so that the usage never names an option the command refuses, nor leaves one out.
 */
const COMMAND_USAGE = {
  list: ["list", "List cards (ids: 12 or #12)"],
  show: ["show <id>", "Show a card"],
  add: ["add <title>", "Add a card"],
  move: ["move <id> <col>", "Move a card (position within the column, 1 = top; default: the end)"],
  edit: ["edit <id>", "Change a card's fields"],
  rm: ["rm <id>", "Remove a card"],
  title: ["title <text>", "Set the board title (the page heading)"],
  validate: ["validate", "Check board.json"],
  help: ["help", "Show this help"],
} as const satisfies Record<Exclude<Command, "step">, readonly [string, string]>;

/** Usage line of each `step` action, then what it does; its keys are also the list of valid actions. */
const STEP_USAGE = {
  add: ["step add <id> <title>", "Add a step at the end"],
  done: ["step done <id> [n]", "Mark step n done (default: the step in progress)"],
  undo: ["step undo <id> <n>", "Mark step n not done"],
  edit: ["step edit <id> <n> <title>", "Rename step n"],
  rm: ["step rm <id> <n>", "Remove step n"],
  block: ["step block <id> <n> <block|none>", "Put step n in a review block (a number from 1), or in none"],
} as const satisfies Record<string, readonly [string, string]>;

/** The usage of `command`: its arguments, then each option it accepts with the value it takes. */
function commandUsage(command: Exclude<Command, "step">): string {
  return [COMMAND_USAGE[command][0], ...COMMAND_OPTIONS[command].map((option: OptionName) => `[--${option} ${OPTION_VALUES[option]}]`)].join(" ");
}

/** Each line of the help's table, a usage and what it does: every command but `step`, then each `step` action. */
const USAGE_LINES: readonly (readonly [string, string])[] = [
  ...HELP_ORDER.map((command) => [commandUsage(command), COMMAND_USAGE[command][1]] as const),
  ...Object.values(STEP_USAGE),
];

/** Width of the usage column of the help, its longest usage's: what comes after it, past one space, says what the line does. */
const USAGE_WIDTH = Math.max(...USAGE_LINES.map(([line]) => line.length));

/** One line of the help: `usage`, padded to {@link USAGE_WIDTH}, then what it does, past one space. */
function helpLine([line, does]: readonly [string, string]): string {
  return `  ${line.padEnd(USAGE_WIDTH)} ${does}`;
}

/** Help text printed by `roadmap help`, built from the usage tables, so that a command and its usage are written once. */
export const HELP = [
  "usage: roadmap <command> [options]",
  "",
  ...USAGE_LINES.map(helpLine),
  "",
  'A value starting with "-" goes after --: roadmap step add 3 -- -title',
  `Columns: ${COLUMNS.map((column) => `${column.id} (${column.title})`).join(", ")}`,
  "Positions and steps count from 1, in the order `show` and `list` print them.",
  "Steps: in a card of the doing column, the first step not done of the lowest open block, else the first not done in no block, is in progress.",
  `Blocks: a block ends with ${BLOCK_END}; it is done when all its steps are.`,
].join("\n");

/** Whether `value` names a command; `Object.hasOwn` so that inherited names like `toString` are refused. */
function isCommand(value: string): value is Command {
  return Object.hasOwn(COMMAND_OPTIONS, value);
}

/** Throws a `UsageError` for the first option given that `command` does not accept. */
function requireOptions(command: Command, given: readonly string[]): void {
  const accepted: readonly OptionName[] = COMMAND_OPTIONS[command];
  const foreign = given.find((option) => !accepted.some((name) => name === option));
  if (foreign !== undefined) {
    throw new UsageError(`option --${foreign} does not apply to ${command}`);
  }
}

/** Throws a `UsageError` if `command`, which takes no argument, was given one. */
function requireNoArgument(command: Command, positionals: readonly string[]): void {
  const [first] = positionals;
  if (first !== undefined) {
    throw new UsageError(`${command} takes no argument, got: ${first}`);
  }
}

/** Local date formatted as YYYY-MM-DD. */
export function localDate(date: Date): string {
  const pad = (part: number): string => String(part).padStart(2, "0");
  return `${String(date.getFullYear())}-${pad(date.getMonth() + 1)}-${pad(date.getDate())}`;
}

/** Suffix printed after a step for each status; a step still to do gets none, so only Done and In progress stand out. */
const TAGS = { done: "  [Done]", doing: "  [In progress]", todo: "" } as const;

/**
 * One-line summary of a card: id, column, title, milestone in brackets when set, and
 * `steps <done> of <total>` when it has any, worded as the page words it, never as a
 * fraction, which reads as one or as a date.
 */
function formatCard(card: Card): string {
  const milestone = card.milestone === "" ? "" : ` [${card.milestone}]`;
  const done = card.steps.filter((step) => step.done).length;
  const progress = card.steps.length === 0 ? "" : `  steps ${String(done)} of ${String(card.steps.length)}`;
  return `${formatId(card.id)}  ${card.column.padEnd(5)}  ${card.title}${milestone}${progress}`;
}

/** Prints a card in full: its summary line, its description when not empty, then its numbered steps (1-based, as the `step` commands expect) with their status tag. */
function printCard(io: Io, card: Card): void {
  io.out(formatCard(card));
  if (card.description !== "") {
    io.out(card.description);
  }
  withStatus(card).forEach((step, i) => {
    const block = step.block === undefined ? "" : `  (block ${String(step.block)})`;
    io.out(`  ${String(i + 1)}. ${step.title}${block}${TAGS[step.status]}`);
  });
  const blocks = cardBlocks(card);
  for (const block of blocks) {
    io.out(`  ${blockLabel(block)}${block.done ? TAGS.done : ""}`);
  }
  if (blocks.length > 0) {
    io.out(`  Each block ends with ${BLOCK_END}.`);
  }
}

/**
 * The line of each run of block numbers a card skips below its highest (`blockGaps`), with the command that shows its
 * steps and their blocks: what `validate` refuses, and what every `step` command says of the card it changed. The
 * command reads the board this one read when it runs in the same environment (`ROADMAP_FILE` set or not alike).
 */
function gapLines(card: Card): string[] {
  return blockGaps(card).map(
    (gap) =>
      `${formatId(card.id)}: no step is in ${formatGap(gap)}, below its highest block (see: pnpm -w roadmap show ${String(card.id)})`,
  );
}

/** A valid `step` action name. */
type StepAction = keyof typeof STEP_USAGE;

/** Whether `value` names a `step` action; `Object.hasOwn` so that inherited names like `toString` are refused. */
function isStepAction(value: string): value is StepAction {
  return Object.hasOwn(STEP_USAGE, value);
}

/** Runs `roadmap step <action> ...`: checks the action and its argument count (a `UsageError` otherwise), applies the change, saves the board and prints the changed card, then each gap in its review blocks (`gapLines`). */
function runStep(args: readonly string[], io: Io): void {
  const [action = "", ...rest] = args;
  if (!isStepAction(action)) {
    throw new UsageError(
      `unknown step action: ${action === "" ? "(none)" : action} (expected: ${Object.keys(STEP_USAGE).join(", ")})`,
    );
  }
  const usage = new UsageError(`expected: ${STEP_USAGE[action][0]}`);
  const board = load(io);
  const today = io.today();
  let next: Board;
  let id: number;
  switch (action) {
    case "add": {
      if (!isTwo(rest)) throw usage;
      const [idText, title] = rest;
      id = parseId(idText);
      next = addStep(board, id, title, today);
      break;
    }
    case "done": {
      if (isOne(rest)) {
        id = parseId(rest[0]);
        next = completeStep(board, id, undefined, today);
        break;
      }
      if (!isTwo(rest)) throw usage;
      id = parseId(rest[0]);
      next = completeStep(board, id, parseStepNumber(rest[1]), today);
      break;
    }
    case "undo": {
      if (!isTwo(rest)) throw usage;
      const [idText, stepNumber] = rest;
      id = parseId(idText);
      next = reopenStep(board, id, parseStepNumber(stepNumber), today);
      break;
    }
    case "edit": {
      if (!isThree(rest)) throw usage;
      const [idText, stepNumber, title] = rest;
      id = parseId(idText);
      next = renameStep(board, id, parseStepNumber(stepNumber), title, today);
      break;
    }
    case "rm": {
      if (!isTwo(rest)) throw usage;
      const [idText, stepNumber] = rest;
      id = parseId(idText);
      next = removeStep(board, id, parseStepNumber(stepNumber), today);
      break;
    }
    case "block": {
      if (!isThree(rest)) throw usage;
      const [idText, stepNumber, block] = rest;
      id = parseId(idText);
      next = setStepBlock(board, id, parseStepNumber(stepNumber), parseBlock(block), today);
      break;
    }
  }
  save(io, next);
  const card = findCard(next, id);
  printCard(io, card);
  // A gap is kept, since renumbering blocks one step at a time passes through one, but said at once by every step
  // command, which may leave one (`block`, `rm`) or change a card that has one.
  gapLines(card).forEach(io.out);
}

/** Checks a column typed on the command line; an unknown one is a `UsageError` listing the valid ids. */
function toColumn(value: string): ColumnId {
  if (!isColumnId(value)) {
    throw new UsageError(`unknown column: ${value} (expected: ${COLUMNS.map((column) => column.id).join(", ")})`);
  }
  return value;
}

/** Parses the `--position` option: a whole number from 1 (1 = top of the column), written without leading zeros, or undefined when absent. The upper bound is checked by `moveCard`. */
function toPosition(value: string | undefined): number | undefined {
  if (value === undefined) {
    return undefined;
  }
  // Within the safe integers too: "9007199254740993" reads as another number.
  if (!/^[1-9]\d*$/.test(value) || !Number.isSafeInteger(Number(value))) {
    throw new UsageError(`invalid position: ${value}`);
  }
  return Number(value);
}

/** Whether exactly one positional argument was given; narrows the array to a one-element tuple. */
function isOne(args: readonly string[]): args is readonly [string] {
  return args.length === 1;
}

/** Whether exactly two positional arguments were given; narrows the array to a pair. */
function isTwo(args: readonly string[]): args is readonly [string, string] {
  return args.length === 2;
}

/** Whether exactly three positional arguments were given; narrows the array to a triple. */
function isThree(args: readonly string[]): args is readonly [string, string, string] {
  return args.length === 3;
}

/** Returns the single positional argument `name`; none or more than one is a `UsageError`. */
function onlyArg(positionals: readonly string[], name: string): string {
  const [value, ...rest] = positionals;
  if (value === undefined || rest.length > 0) {
    throw new UsageError(`expected exactly one argument: ${name}`);
  }
  return value;
}

/**
 * What a board file that cannot be used asks of its user, by the kind of its damage, never by
 * its form: `restore` it from the last commit when its content is the damage (missing, not
 * UTF-8, not JSON, an invalid board, written otherwise than a command writes it), which no
 * command writes, so that nothing of it is lost; `move` the directory that stands in its place
 * away; `permit` its reading; `resolve` a merge's conflict it holds, which a restore would lose.
 */
type Remedy = "restore" | "move" | "permit" | "resolve";

/** The remedy of a read the system refused, by the error's code; none for another failure (a disk's), which no command mends. */
const READ_REMEDIES: ReadonlyMap<unknown, Remedy> = new Map([
  ["ENOENT", "restore"],
  ["EISDIR", "move"],
  ["EACCES", "permit"],
  ["EPERM", "permit"],
]);

/**
 * The board file cannot be used: its error says why, and `run` adds the remedy of its kind
 * ({@link remedyOf}) after bounding the reason.
 */
class DamageError extends BoardError {
  /** The board file, as named in messages. */
  readonly file: string;
  /** What the user can do, or `undefined` when no command mends it. */
  readonly remedy: Remedy | undefined;

  /** `message` says what is wrong; `file` is the board file, as named in messages; `remedy` what mends it, if anything. */
  constructor(message: string, file: string, remedy: Remedy | undefined) {
    super(message);
    this.file = file;
    this.remedy = remedy;
  }
}

/**
 * The first line of `bytes` that a merge's conflict marks (seven `<`, `=`, `|` or `>`, then the
 * line's end or a space), counted from 1, or `undefined` when none does.
 */
function conflictLine(bytes: Uint8Array): number | undefined {
  const index = new TextDecoder().decode(bytes).split("\n").findIndex((line) => /^(?:<{7}|={7}|\|{7}|>{7})(?: |$)/u.test(line));
  return index < 0 ? undefined : index + 1;
}

/**
 * Reads and validates the board file, accepting it only exactly as the CLI writes it
 * (`parseBoardBytes`): a file that cannot be read, malformed JSON, an invalid board or a file
 * no command wrote (not UTF-8, a byte order mark) is a `DamageError` naming the file (exit
 * code 1) with the remedy of its kind.
 */
function load(io: Io): Board {
  let bytes: Uint8Array;
  try {
    bytes = io.read();
  } catch (error: unknown) {
    throw new DamageError(`cannot read ${io.file}: ${failure(error)}`, io.file, READ_REMEDIES.get(Reflect.get(Object(error), "code")));
  }
  try {
    return parseBoardBytes(bytes);
  } catch (error: unknown) {
    // The file is named here, so the model stays free of any file context.
    const conflict = error instanceof SyntaxError ? conflictLine(bytes) : undefined;
    if (conflict !== undefined) {
      throw new DamageError(`invalid ${io.file}: it holds a merge's conflict markers, from line ${String(conflict)}`, io.file, "resolve");
    }
    // `parseBoardBytes` throws only `BoardError`s past the JSON parser.
    const reason = error instanceof SyntaxError ? `not JSON: ${error.message}` : failure(error);
    throw new DamageError(`invalid ${io.file}: ${reason}`, io.file, "restore");
  }
}

/** The command that checks the board again, once the user mended it by hand. */
const CHECK_AGAIN = "then check again (see: pnpm -w roadmap validate)";

/**
 * What follows the reason of `error`: the remedy of its kind, each a runnable hint. A restore
 * runs `git checkout HEAD --` from the last commit, never from the index, which may hold the
 * damage staged, with the file's absolute path as one word of a shell (`shellWord`), so that it
 * runs from any directory, an interactive shell's history expansion included; none for a path
 * holding a character `oneLine` would escape (`firstUnsafe`), which a terminal would not show as
 * written.
 */
function remedyOf(error: DamageError): string {
  switch (error.remedy) {
    case "restore": {
      const word = shellWord(error.file);
      return firstUnsafe(word) === undefined ? ` (see: git checkout HEAD -- ${word})` : "";
    }
    case "move":
      return `: a directory stands in its place: move it away, ${CHECK_AGAIN}`;
    case "permit":
      return `: make it readable, ${CHECK_AGAIN}`;
    case "resolve":
      return `: resolve the conflict, ${CHECK_AGAIN}`;
    case undefined:
      return "";
  }
}

/** Writes the board back in its stable serialization, so each change is a minimal git diff. */
function save(io: Io, board: Board): void {
  io.write(serializeBoard(board));
}

/**
 * Parses the options and dispatches one command; errors are thrown and turned into an exit code by `run`.
 * Options are strict: an unknown one throws a `TypeError` from `parseArgs`, and one the command does not
 * accept, like an argument given to a command that takes none, is a `UsageError`.
 */
function execute(args: readonly string[], io: Io): void {
  const [name, ...rest] = args;
  if (name === undefined) {
    throw new UsageError("expected a command");
  }
  const { values, positionals } = parseArgs({ args: rest, allowPositionals: true, strict: true, options: OPTIONS });
  if (!isCommand(name)) {
    throw new UsageError(`unknown command: ${name}`);
  }
  requireOptions(name, Object.keys(values));

  switch (name) {
    case "help": {
      requireNoArgument(name, positionals);
      io.out(HELP);
      return;
    }
    case "list": {
      requireNoArgument(name, positionals);
      const column = values.column === undefined ? undefined : toColumn(values.column);
      const cards = load(io).cards.filter((card) => column === undefined || card.column === column);
      if (cards.length === 0) {
        io.out("(no cards)");
      }
      for (const card of cards) {
        io.out(formatCard(card));
      }
      return;
    }
    case "show": {
      const card = findCard(load(io), parseId(onlyArg(positionals, "id")));
      printCard(io, card);
      io.out(`created ${card.createdAt}, updated ${card.updatedAt}`);
      return;
    }
    case "add": {
      const title = onlyArg(positionals, "title");
      const result = addCard(
        load(io),
        {
          title,
          description: values.desc,
          column: values.column === undefined ? undefined : toColumn(values.column),
          milestone: values.milestone,
        },
        io.today(),
      );
      save(io, result.board);
      io.out(`added: ${formatCard(result.card)}`);
      return;
    }
    case "move": {
      if (!isTwo(positionals)) {
        throw new UsageError(`expected: ${commandUsage("move")}`);
      }
      const [idText, column] = positionals;
      const id = parseId(idText);
      const target = toColumn(column);
      save(io, moveCard(load(io), id, target, toPosition(values.position), io.today()));
      io.out(`moved: ${formatId(id)} → ${target}`);
      return;
    }
    case "edit": {
      const id = parseId(onlyArg(positionals, "id"));
      const patch: EditInput = { title: values.title, description: values.desc, milestone: values.milestone };
      save(io, editCard(load(io), id, patch, io.today()));
      io.out(`edited: ${formatId(id)}`);
      return;
    }
    case "rm": {
      const id = parseId(onlyArg(positionals, "id"));
      save(io, removeCard(load(io), id));
      io.out(`removed: ${formatId(id)}`);
      return;
    }
    case "title": {
      const title = onlyArg(positionals, "title");
      const board = setTitle(load(io), title);
      save(io, board);
      io.out(`title: ${board.title}`);
      return;
    }
    case "step": {
      runStep(positionals, io);
      return;
    }
    case "validate": {
      requireNoArgument(name, positionals);
      const board = load(io);
      const gaps = board.cards.flatMap(gapLines);
      if (gaps.length > 0) {
        gaps.forEach(io.out);
        throw new BoardError(`${String(gaps.length)} gap(s) in the review blocks of ${io.file}, listed above`);
      }
      io.out(`valid board: ${String(board.cards.length)} card(s)`);
      return;
    }
  }
}

/**
 * Testable entry point: returns the exit code: 0 on success, 1 when the command failed,
 * 2 for a usage error. Every error is one `error:` line, never a stack trace, made safe by
 * `oneLine`: what it quotes (an argument, a field of the board file, the JSON parser's
 * excerpt of it) can neither drive the terminal nor forge a second line, and is bounded.
 */
export function run(args: readonly string[], io: Io): number {
  try {
    execute(args, io);
    return 0;
  } catch (error) {
    // parseArgs reports unknown or malformed options as TypeErrors with a code.
    if (error instanceof UsageError || error instanceof ArgumentError || (error instanceof TypeError && "code" in error)) {
      // The reason alone is bounded, so that where to read the usage is always said.
      io.err(`error: ${oneLine(error.message)} (see: pnpm -w roadmap help)`);
      return 2;
    }
    if (error instanceof BoardError) {
      // The reason alone is bounded, then the remedy is added whole.
      io.err(`error: ${oneLine(error.message)}${error instanceof DamageError ? remedyOf(error) : ""}`);
      return 1;
    }
    throw error;
  }
}

/**
 * Describes why a file operation failed, for an `error:` line that already names the file:
 * a system error by its stable code (`ENOENT`, `EACCES`, `ERR_ENCODING_INVALID_ENCODED_DATA`),
 * since Node's sentence repeats the path and may change; anything else by its message.
 */
export function failure(error: unknown): string {
  if (error instanceof Error) {
    return "code" in error && typeof error.code === "string" ? error.code : error.message;
  }
  return String(error);
}

/** A stream as `guardStreams` needs it: one that reports its failures as `error` events. */
export interface ErrorSource {
  /** Registers `listener` for the stream's `error` events (its result is not used). */
  readonly on: (event: "error", listener: (error: Error) => void) => unknown;
}

/**
 * Applies the command-line contract to the output streams, which fail after `run` returned:
 * - a closed stdout (a reader gone, as with `| head`) is not an error: what nobody reads is
 *   dropped, and the exit code stays the outcome of the command;
 * - any other stdout failure is one `error:` line on stderr, then `failed` is called, which sets
 *   the exit code (see `exitAfterStreamFailure`);
 * - a stderr failure is ignored, since there is nowhere left to report it: the exit code still tells.
 *
 * Never a stack trace: without a listener, Node would throw the stream error.
 */
export function guardStreams(stdout: ErrorSource, stderr: ErrorSource & { readonly write: (text: string) => unknown }, failed: () => void): void {
  stderr.on("error", () => undefined);
  stdout.on("error", (error) => {
    if ("code" in error && error.code === "EPIPE") {
      return;
    }
    stderr.write(`error: cannot write to stdout: ${failure(error)}\n`);
    failed();
  });
}

/** The exit code once stdout failed: 1 after a success, unchanged after a failure (a usage error keeps its 2). */
export function exitAfterStreamFailure(code: number | string | null | undefined): number | string | null | undefined {
  return code === 0 ? 1 : code;
}
